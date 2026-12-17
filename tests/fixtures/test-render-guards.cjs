'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const {spawnSync} = require('node:child_process');
if (process.argv[2] === '--render-check') {
    console.log('NOT RUN no desktop');
    process.exitCode = 2;
    return;
}
const runner = path.join(__dirname, 'compare-rendering.cjs');
const directory = fs.mkdtempSync(path.join(os.tmpdir(), 'tabtty-render-'));
const run = (...args) => spawnSync(process.execPath, [runner, ...args], {encoding: 'utf8'});
try {
    const report = JSON.parse(fs.readFileSync(process.argv[2]));
    const {traces, repetitions, paths} = require('./render-plan.cjs');
    const {identifyTrace, validate} = require('./render-validation.cjs');
    const trace = identifyTrace(report);
    const summary = path.join(directory, 'summary.md');
    function syntheticPath(config) {
        const {batch, reuse} = paths[config];
        const data = Object.assign(structuredClone(report), {config, fullRuns: batch ? 40 : 4800,
            warmHits: reuse ? 39 : 0, warmBuilds: reuse ? 1 : 40});
        for (const phase of [data.follow, data.browse]) {
            for (const part of [phase.active, phase.drain]) {
                if (!batch) part.GroupedCells = 0;
                if (!reuse) {
                    part.RebuiltRows += part.ReusedRows;
                    part.ReusedRows = 0;
                }
            }
        }
        return data;
    }
    const reference = syntheticPath('reference');
    const trials = Array.from({length: repetitions}, (_, i) =>
        ({trace, config: 'reference', repetition: i + 1, data: structuredClone(reference)}));
    function comparison() {
        require('./summarize-rendering.cjs')(trials, summary);
        return fs.readFileSync(summary, 'utf8').split('\n')
            .find(line => line.startsWith(`| ${trace} | browse | reference |`));
    }
    assert.ok(!comparison().includes('–'), 'Complete trial group omitted');
    const swapped = trials.map(t => ({...t, trace: traces.find(name => name !== t.trace)}));
    const checked = require('./summarize-rendering.cjs')(swapped, summary);
    assert.ok(checked.every(t => t.error), 'A complete reference group under the wrong input passed');
    function rejectSummary(change, message) {
        const saved = trials.at(-1);
        trials[trials.length - 1] = structuredClone(saved);
        change(trials.at(-1));
        assert.ok(comparison().endsWith('– | – | – | – |'), message);
        assert.match(fs.readFileSync(summary, 'utf8'), /\| Failed \|/);
        trials[trials.length - 1] = saved;
    }
    rejectSummary(t => delete t.data.searchBeforeEnd, 'Legacy report counted as a valid comparison');
    rejectSummary(t => delete t.data.browse.tailBeforeEnd, 'Missing live tail observation counted as valid');
    rejectSummary(t => delete t.data.follow.tailAtSettlement, 'Missing follow settlement counted as valid');
    rejectSummary(t => delete t.data.browse.tailAtSettlement, 'Missing browse settlement counted as valid');
    rejectSummary(t => t.data.browse.tailBeforeEnd.StaleDrawings = 83, 'Recovered stale drawings counted as valid');
    rejectSummary(t => t.data.browse.tailBeforeEnd.Changed = false, 'Frozen tail counted as valid');
    rejectSummary(t => delete t.data.searchLost, 'Missing search retention check counted as valid');
    rejectSummary(t => delete t.data.follow.active.CpuMs, 'Missing CPU counted as valid');
    rejectSummary(t => t.data.browse.active.Draw = [-1], 'Negative drawing sample counted as valid');
    rejectSummary(t => t.data.searchAtCompletion.FirstColumn = 10, 'Invisible search counted as valid');
    rejectSummary(t => t.data.text += 'changed', 'Different recording counted as valid');
    rejectSummary(t => t.data.config = 'both', 'Wrong configuration counted as valid');
    rejectSummary(t => t.error = 'Runtime failure', 'Saved failure was ignored');
    rejectSummary(t => delete t.data, 'Missing report counted as valid');
    trials.at(-1).repetition = 1;
    assert.ok(comparison().endsWith('– | – | – | – |'), 'Duplicate repetition counted as complete');
    const file = path.join(directory, 'trial.json');
    fs.writeFileSync(file, JSON.stringify(report));
    assert.equal(run(file).status, 0, 'Expected a complete trial to pass');
    function rejectEdit(source, keys, edit, label = edit) {
        const data = structuredClone(source);
        edit(keys.reduce((part, key) => part[key], data));
        const message = [source.config, ...keys, 'accepted', label].join(' ');
        assert.throws(() => validate(data), /./, message);
        return data;
    }
    const invalidReport = edit => rejectEdit(report, [], edit);
    function rejectCounter(source, phase, interval, edit, label) {
        const data = rejectEdit(source, [phase, interval], edit, label);
        const trial = {trace, config: source.config, repetition: 1, data};
        const group = source.config === 'reference' ? [trial] : [trials[0], trial];
        const checked = require('./summarize-rendering.cjs')(group, summary);
        assert.ok(checked.at(-1).error, [source.config, phase, interval, label].join(' '));
    }
    for (const [config, options] of Object.entries(paths)) {
        const source = syntheticPath(config);
        validate(source);
        for (const phase of ['follow', 'browse']) for (const interval of ['active', 'drain']) {
            for (const [flag, counter] of [['batch', 'GroupedCells'], ['reuse', 'ReusedRows']]) {
                if (options[flag]) continue;
                rejectCounter(source, phase, interval, part => part[counter] = 2, counter);
            }
            rejectCounter(source, phase, interval, p => p.RebuiltRows++, 'extra rebuilt row');
            rejectCounter(source, phase, interval, p => p.Draw.push(1), 'drawing without rows');
        }
    }
    invalidReport(d => Object.assign(d.scrollEvidence[0], {RequestedBytes: 1, RenderedBytes: 1}));
    invalidReport(d => d.scrollEvidence.at(-1).RenderedBytes = Number.MAX_SAFE_INTEGER);
    invalidReport(d => d.scrollEvidence[1].RequestedBytes = d.scrollEvidence[0].RequestedBytes - 1);
    invalidReport(d => {
        for (const step of [d.settings.schedule.at(-1), d.visits.at(-1), d.scrollEvidence.at(-1).Step])
            step.Action = 'Row';
    });
    invalidReport(d => d.browse.tailBeforeEnd.RenderedBytes = d.scrollEvidence.at(-1).RequestedBytes + 1);
    invalidReport(d => d.browse.tailBeforeEnd.RequiredBytes--);
    invalidReport(d => d.follow.tailBeforeEnd = d.browse.tailBeforeEnd);
    invalidReport(d => d.follow.active.Scroll.push(1));
    invalidReport(d => d.browse.drain.Accept.push(1));
    invalidReport(d => Object.assign(d.checkpoints[0], {first:4959, end:4999}));
    invalidReport(d => d.checkpoints[3].retained = '0'.repeat(64));
    invalidReport(d => d.searchBeforeEnd.End = 5000);
    invalidReport(d => d.searchLost = true);
    for (const [phase, key] of [['follow', 'tailAtSettlement'], ['browse', 'tailBeforeEnd'],
        ['browse', 'tailAtSettlement']]) {
        const invalidTail = edit => rejectEdit(report, [phase, key], edit);
        for (const field of ['StaleDrawings', 'Changed', 'RequiredBytes', 'RenderedBytes'])
            rejectEdit(report, [phase, key], point => delete point[field], 'missing ' + field);
        invalidTail(point => point.StaleDrawings = 1);
        invalidTail(point => point.StaleDrawings = -1);
        invalidTail(point => point.Changed = false);
        invalidTail(point => point.Changed = 'true');
        invalidTail(point => point.RenderedBytes = point.RequiredBytes - 1);
        invalidTail(point => point.RenderedBytes = point.RequiredBytes = 1);
        invalidTail(point => point.RenderedBytes = Number.MAX_SAFE_INTEGER);
    }
    for (const name of ['follow', 'browse']) {
        for (const interval of ['active', 'drain']) {
            // One rebuilt row with 59 two-cell runs and two individual submissions.
            const boundary = structuredClone(report);
            Object.assign(boundary[name][interval], {Draw:[1], ReusedRows:39, RebuiltRows:1,
                GroupedCells:118, TextRuns:61});
            validate(boundary);
            const overflow = (edit, label) => rejectCounter(boundary, name, interval, edit, label);
            overflow(p => p.ReusedRows--, 'missing reused row');
            overflow(p => p.GroupedCells++, 'grouped and individual cells exceed one row');
            overflow(p => Object.assign(p, {GroupedCells:121, TextRuns:2}), 'grouped cells exceed one row');
            overflow(p => Object.assign(p, {GroupedCells:0, TextRuns:121}), 'individual cells exceed one row');
            overflow(p => Object.assign(p, {GroupedCells:2288, TextRuns:1732}), 'impossible mixed row');
            const invalid = edit => rejectEdit(report, [name, interval], edit);
            for (const key of Object.keys(report[name][interval]))
                rejectEdit(report, [name, interval], part => delete part[key], 'missing ' + key);
            for (const key of ['Draw', 'Snapshot', 'Scroll', 'Accept']) {
                for (const value of [-1, NaN, Infinity, null, '1'])
                    rejectEdit(report, [name, interval], part => part[key].push(value), key + ' ' + typeof value + ' ' + value);
            }
            invalid(part => part.CpuMs = -1);
            invalid(part => part.BackgroundCpuPercent = 101);
            invalid(part => part.Allocated = 0.5);
            invalid(part => part.BytesPerSecond += 1);
            invalid(part => part.GroupedCells = 1);
            invalid(part => Object.assign(part, {TextRuns:0, GroupedCells:2}));
            invalid(part => Object.assign(part, {TextRuns:1, GroupedCells:0, RebuiltRows:0}));
            invalid(part => Object.assign(part, {TextRuns:1, GroupedCells:121}));
        }
        const shortDrain = structuredClone(report);
        Object.assign(shortDrain[name].drain, {BackgroundCpuPercent:null, Draw:[], Snapshot:[],
            TextRuns:0, GroupedCells:0, ReusedRows:0, RebuiltRows:0});
        validate(shortDrain);
        for (const key of ['TextRuns','GroupedCells','ReusedRows','RebuiltRows'])
            rejectEdit(shortDrain, [name, 'drain'], part => part[key] = 1, key + ' without a drawing');
    }
    function reject(change, message) {
        const edited = structuredClone(report);
        change(edited);
        fs.writeFileSync(file, JSON.stringify(edited));
        assert.equal(run(file).status, 1, message);
    }
    reject(data => data.checkpoints.pop(), 'Missing checkpoint passed');
    reject(data => delete data.follow.active.CpuMs, 'Missing active CPU passed');
    reject(data => data.follow.active.Draw = [-1], 'Negative drawing time passed');
    reject(data => data.eofMs = -1, 'Negative finalization time passed');
    reject(data => delete data.PeakWorkingSet64, 'Missing peak working set passed');
    reject(data => data.checkpoints[0].drawing = 'invalid', 'Invalid checkpoint digest passed');
    reject(data => delete data.settings.traceDigest, 'Unidentified input passed');
    reject(data => data.settings.traceDigest = '0'.repeat(64), 'Unknown input passed');
    reject(data => data.raw = data.payload = '0'.repeat(64), 'Matching but incorrect Raw and payload passed');
    reject(data => data.checkpoints[3] = data.checkpoints[2], 'Duplicate checkpoint passed');
    reject(data => data.searchSurvived = false, 'Lost search passed');
    for (const point of ['searchAtCompletion', 'searchBeforeEnd']) {
        reject(data => delete data[point], 'Missing search viewport passed at ' + point);
        reject(data => data[point].Row = data[point].First - 1, 'Match above viewport passed at ' + point);
        reject(data => data[point].Row = data[point].End, 'Match below viewport passed at ' + point);
        reject(data => Object.assign(data[point], {FirstColumn:59, EndColumn:120}), 'Hidden match passed at ' + point);
        reject(data => data[point].FirstColumn = 1, 'Clipped start passed at ' + point);
        reject(data => data[point].EndColumn = 8, 'Clipped end passed at ' + point);
        reject(data => delete data[point].MatchEnd, 'Missing match extent passed at ' + point);
        reject(data => data[point].MatchEnd = 1, 'Truncated search text passed at ' + point);
    }
    reject(data => data.follow.active.ElapsedMs += 10, 'Mismatched offer boundary passed');
    reject(data => data.browse.writeDeltaMs += 10, 'Invalid write delay passed');
    for (const action of ['Row', 'Page', 'Search', 'End']) {
        const entry = data => data.scrollEvidence.find(e => e.Step.Action === action);
        reject(data => entry(data).RenderedBytes = entry(data).RequestedBytes - 1, 'Stale ' + action + ' passed');
        reject(data => Object.assign(entry(data), {Pending:true, Replaced:false}), 'Pending ' + action + ' passed');
    }
    const result = run(directory, __filename, process.execPath);
    assert.equal(result.status, 2, result.stderr || 'Unavailable desktop must retain the NOT RUN exit code');
    assert.match(result.stdout, /NOT RUN no desktop/);
} finally {
    fs.rmSync(directory, {recursive:true});
}
