'use strict';
const assert = require('node:assert/strict');
const {createHash} = require('node:crypto');
const {inputs, paths, traces, configs, repetitions} = require('./render-plan.cjs');

// Derive both identities from the generators, independently of the submitted files.
function expectedInput(trace) {
    const bytes = require('./' + inputs[trace].generator);
    const seed = '\x1b[?25l' + Array.from({length:5000}, (_, row) => row >= 4960
        ? 'M'.repeat(120) : 'seed-' + String(row).padStart(4, '0') + ' ' + 'M'.repeat(110)).join('\r\n');
    function payload(size) {
        const repeated = Buffer.alloc(size, bytes);
        return Buffer.concat([Buffer.from('\r\n'), repeated.subarray(0, repeated.lastIndexOf(10) + 1),
            Buffer.from('\r\n\x1b[0mEND\rDONE')]);
    }
    const follow = payload(2 * 1024 * 1024), browse = payload(288 * 1024);
    const followEnd = Buffer.byteLength(seed) + follow.length;
    const browseStart = followEnd + Buffer.byteLength('\r\n' + seed);
    return {
        digest: createHash('sha256').update(bytes).digest('hex').toUpperCase(),
        raw: createHash('sha256').update(seed).update(follow).update('\r\n').update(seed).update(browse)
            .digest('hex').toUpperCase(),
        follow: follow.length, browse: browse.length, followEnd, browseStart, browseEnd: browseStart + browse.length
    };
}
const expected = Object.fromEntries(traces.map(trace => [trace, expectedInput(trace)]));
function identifyTrace(data) {
    return traces.find(trace => expected[trace].digest === data?.settings?.traceDigest);
}

const nonnegative = value => Number.isFinite(value) && value >= 0;
const count = value => Number.isSafeInteger(value) && value >= 0;
function checkDigest(value) {
    assert.ok(typeof value === 'string' && /^[0-9A-F]{64}$/.test(value), 'Invalid SHA-256 digest');
}

function validateInterval(part, drain, {batch, reuse}) {
    for (const key of ['Draw', 'Snapshot', 'Accept', 'Scroll'])
        assert.ok(Array.isArray(part[key]) && part[key].every(nonnegative), 'Invalid duration samples for ' + key);
    for (const key of ['CpuMs', 'GcMs', 'ElapsedMs', 'BytesPerSecond'])
        assert.ok(nonnegative(part[key]), 'Missing or invalid ' + key);
    for (const key of ['Bytes', 'Allocated', 'TextRuns', 'GroupedCells', 'ReusedRows', 'RebuiltRows'])
        assert.ok(count(part[key]), 'Missing or invalid ' + key);
    if (!batch) assert.equal(part.GroupedCells, 0, 'Grouped cells with batching disabled');
    if (!reuse) assert.equal(part.ReusedRows, 0, 'Reused rows with reuse disabled');
    // Each callback covers a full pane. Reused rows submit no new text.
    const {Draw, ReusedRows, RebuiltRows, TextRuns, GroupedCells} = part;
    assert.equal(RebuiltRows + ReusedRows, 40 * Draw.length, 'Row counts disagree with drawing callbacks');
    assert.ok(GroupedCells !== 1 && GroupedCells <= 120 * TextRuns,
        'Grouped cells inconsistent with the text run count');
    // Each grouped run uses at least two cells. All remaining runs use at least one.
    const minimumSingles = Math.max(0, TextRuns - Math.floor(GroupedCells / 2));
    assert.ok(GroupedCells + minimumSingles <= 120 * RebuiltRows, 'Text exceeds rebuilt row capacity');
    // A short drain can finish without a system CPU tick or another drawing.
    const background = part.BackgroundCpuPercent;
    assert.ok((drain && background === null) || (nonnegative(background) && background <= 100),
        'Invalid background CPU percentage');
    assert.equal(part.BytesPerSecond, 1000 * part.Bytes / Math.max(part.ElapsedMs, 0.001));
}

function checkTail(point, label, required, upper = required) {
    assert.ok(point, 'Missing tail observation at ' + label);
    assert.equal(point.StaleDrawings, 0, 'Stale or uncounted tail drawings at ' + label);
    assert.equal(point.Changed, true, 'No tail update at ' + label);
    assert.equal(point.RequiredBytes, required, 'Incorrect required byte position at ' + label);
    assert.ok(count(point.RenderedBytes) && required <= point.RenderedBytes && point.RenderedBytes <= upper,
        'Invalid rendered byte position at ' + label);
}

function validate(data, expectedConfig = data?.config, trace = identifyTrace(data)) {
    assert.ok(data && configs.includes(data.config), 'Missing report or unknown drawing path');
    assert.equal(data.config, expectedConfig, 'Unexpected drawing path');
    const {reuse, batch} = paths[data.config];
    assert.ok(traces.includes(trace), 'Missing or unrecognized input digest');
    assert.equal(data.settings.traceDigest, expected[trace].digest, 'Input differs from the declared trace');
    assert.equal(data.payload, expected[trace].raw, 'Payload differs from the generated input');
    assert.equal(data.raw, data.payload, 'Raw differs from the supplied payload');
    checkDigest(data.text);
    checkDigest(data.terminal);
    assert.equal(data.copied, 'seed-4319 ' + 'M'.repeat(110) + '\r\nseed-4320');
    assert.ok(nonnegative(data.eofMs), 'Invalid EOF duration');
    assert.ok(count(data.PeakWorkingSet64) && data.PeakWorkingSet64 > 0, 'Invalid working set');
    assert.equal(data.settings.SessionBackend, 'rust');
    for (const key of ['AutomationFontPoints', 'rowHeight', 'dpi', 'Width', 'Height', 'ViewportWidth', 'ViewportHeight'])
        assert.ok(Number.isFinite(data.settings[key]) && data.settings[key] > 0, 'Invalid ' + key);
    assert.ok(count(data.settings.processors) && data.settings.processors > 0 && count(data.settings.tier));
    for (const key of ['AutomationFontFamily', 'mode', 'runtime', 'os'])
        assert.ok(typeof data.settings[key] === 'string' && data.settings[key].length, 'Missing ' + key);
    assert.deepEqual([data.settings.startMs, data.settings.spacingMs, data.settings.searchHoldMs], [150, 150, 500]);
    assert.deepEqual(data.checkpoints.map(p => [p.phase, p.pane, p.first, p.end]), [
        ['follow', 'tail', 4960, 5000], ['warm', 'history', 4399, 4439],
        ['browse', 'tail', 4960, 5000], ['browse', 'history', 4960, 5000]
    ], 'Expected all four distinct drawing checkpoints');
    for (const point of data.checkpoints) {
        for (const key of ['retained', 'cells', 'drawing']) checkDigest(point[key]);
        assert.ok(count(point.CursorRow) && point.CursorRow < 5000 &&
            count(point.CursorColumn) && point.CursorColumn < 120);
    }
    const [, , tail, history] = data.checkpoints;
    for (const key of ['retained', 'cells', 'CursorRow', 'CursorColumn'])
        assert.equal(tail[key], history[key], 'Settled panes disagree on ' + key);
    assert.ok(count(data.peakLayout) && data.peakLayout > 0 && data.peakLayout <= 128 * 1024 * 1024);
    assert.equal(data.warmHits, reuse ? 39 : 0);
    assert.equal(data.warmBuilds, reuse ? 1 : 40);
    assert.equal(data.fullRuns, batch ? 40 : 4800);
    for (const name of ['follow', 'browse']) {
        const phase = data[name];
        validateInterval(phase.active, false, paths[data.config]);
        validateInterval(phase.drain, true, paths[data.config]);
        assert.equal(phase.offered, expected[trace][name]);
        assert.equal(phase.durationMs, name === 'follow' ? 2000 : 3000);
        assert.ok(Number.isFinite(phase.lastWriteMs) && phase.lastWriteMs > 0);
        assert.equal(phase.offeredBytesPerSecond, phase.offered * 1000 / phase.lastWriteMs);
        assert.equal(phase.active.ElapsedMs, phase.lastWriteMs, 'The active interval must end at the last write');
        assert.equal(phase.writeDeltaMs, phase.lastWriteMs - phase.durationMs);
        assert.ok(phase.active.Draw.length && phase.active.Snapshot.length);
        assert.ok(phase.active.TextRuns > 0 && phase.active.RebuiltRows > 0);
        if (batch) assert.ok(phase.active.GroupedCells > 0);
        if (reuse && phase === data.browse) assert.ok(phase.active.ReusedRows > 0);
        assert.equal(phase.active.Bytes + phase.drain.Bytes, phase.offered);
    }
    validateBrowsing(data, expected[trace]);
}

function validateBrowsing(data, {followEnd, browseStart, browseEnd}) {
    for (const part of [data.follow.active, data.follow.drain, data.browse.drain]) {
        assert.equal(part.Scroll.length, 0, 'Unexpected scroll outside active browsing');
        assert.equal(part.Accept.length, 0, 'Unexpected action outside active browsing');
    }
    assert.ok(data.follow.tailBeforeEnd == null, 'Unexpected End during follow');
    checkTail(data.follow.tailAtSettlement, 'follow settlement', followEnd);
    checkTail(data.browse.tailAtSettlement, 'browse settlement', browseEnd);
    // A matching reference alone cannot prove that the requested operations ran.
    assert.deepEqual(data.settings.schedule.map(s => [s.Action, s.SeedRow, s.Scrolls]), [
        ...[4398, 4397, 4396, 4395, 4396, 4397, 4398, 4399].map(row => ['Row', row, true]),
        ['Page', 4359, true], ['Page', 4319, true], ['Select', 4319, false], ['Copy', 4319, false],
        ['Search', 4239, true], ['End', null, true]
    ], 'Unexpected history browsing schedule');
    assert.deepEqual(data.visits, data.settings.schedule.filter(step => step.Scrolls));
    assert.equal(data.visits.length, data.browse.active.Scroll.length);
    assert.equal(data.settings.schedule.length, data.browse.active.Accept.length);
    assert.equal(data.searchSurvived, true);
    assert.equal(data.searchLost, false, 'Missing or interrupted search retention');
    for (const point of ['searchAtCompletion', 'searchBeforeEnd']) {
        const {Row, First, End, FirstColumn, EndColumn, MatchStart, MatchEnd} = data[point] ?? {};
        assert.ok([Row, First, End, FirstColumn, EndColumn, MatchStart, MatchEnd].every(Number.isSafeInteger) &&
            0 <= First && First <= Row && Row < End && End <= 5000 && End - First === 40 &&
            MatchStart === 0 && MatchEnd === 'seed-4239'.length &&
            0 <= FirstColumn && FirstColumn <= MatchStart && MatchEnd <= EndColumn && EndColumn <= 120,
            'Expected the whole search match inside the painted viewport at ' + point);
    }
    assert.deepEqual(data.scrollEvidence.map(e => e.Step), data.visits);
    let lastRequest = browseStart, lastDrawing = browseStart;
    for (const {RequestedBytes, RenderedBytes, Pending, Replaced} of data.scrollEvidence) {
        assert.equal(typeof Pending, 'boolean');
        assert.equal(typeof Replaced, 'boolean');
        assert.ok(Number.isSafeInteger(RequestedBytes) && Number.isSafeInteger(RenderedBytes));
        assert.ok(lastRequest <= RequestedBytes && RequestedBytes <= RenderedBytes &&
            lastDrawing <= RenderedBytes && RenderedBytes <= browseEnd, 'Invalid scroll byte positions');
        lastRequest = RequestedBytes;
        lastDrawing = RenderedBytes;
        assert.ok(!Pending || Replaced, 'Pending scroll used a stale snapshot');
    }
    const [search, end] = data.scrollEvidence.slice(-2);
    checkTail(data.browse.tailBeforeEnd, 'return from search', search.RequestedBytes, end.RequestedBytes);
}

// A saved error can also describe the process or desktop. Never clear it
// just because the accompanying measurements look valid.
function validateTrials(trials) {
    const checked = trials.map(trial => ({...trial}));
    for (const trial of checked) {
        if (trial.error) continue;
        try {
            assert.ok(traces.includes(trial.trace) && configs.includes(trial.config), 'Unknown input or path');
            assert.ok(Number.isInteger(trial.repetition) && trial.repetition >= 1 &&
                trial.repetition <= repetitions, 'Invalid repetition');
            assert.equal(checked.filter(t => t.trace === trial.trace && t.config === trial.config &&
                t.repetition === trial.repetition).length, 1, 'Duplicate repetition');
            validate(trial.data, trial.config, trial.trace);
        } catch (error) {
            trial.error = error.message;
        }
    }
    for (const trace of traces) {
        const group = checked.filter(t => t.trace === trace && !t.error);
        const reference = group.find(t => t.config === 'reference')?.data;
        for (const trial of group) {
            try {
                assert.ok(reference, 'No valid reference');
                for (const key of ['settings','payload','text','terminal','copied','visits','checkpoints'])
                    assert.deepEqual(trial.data[key], reference[key], key + ' differs from reference');
            } catch (error) {
                trial.error = error.message;
            }
        }
    }
    return checked;
}

module.exports = {identifyTrace, validate, validateTrials};
