'use strict';
const fs = require('node:fs');
const {traces, configs, repetitions} = require('./render-plan.cjs');
const {validateTrials} = require('./render-validation.cjs');
const ascending = values => values.toSorted((a, b) => a - b);
const median = values => medianOfSorted(ascending(values));
function medianOfSorted(sorted) {
    return (sorted[Math.floor((sorted.length - 1) / 2)] + sorted[Math.floor(sorted.length / 2)]) / 2;
}
const fixed = n => n == null ? '–' : n.toFixed(2);
const mib = n => fixed(n / 1048576);
function distribution(values) {
    if (!values.length) return '0';
    const sorted = ascending(values);
    return [values.length, fixed(medianOfSorted(sorted)), fixed(sorted[Math.ceil(values.length * 0.95) - 1]),
        fixed(sorted.at(-1))].join(' / ');
}

module.exports = function summarize(saved, output) {
    const trials = validateTrials(saved);
    const lines = ['# WPF comparison measurements', '',
        'The tables include every scheduled trial in execution order. A trial uses one fresh process for both workloads.',
        'Drawing and scrolling end at WPF callbacks. The comparison does not measure pixel presentation.', ''];
    function table(columns) {
        lines.push('| ' + columns.join(' | ') + ' |', '|' + ' --- |'.repeat(columns.length));
    }
    function row(...values) { lines.push('| ' + values.join(' | ') + ' |'); }
    const workloads = ['follow', 'browse'];
    lines.push('## Active interval differences', '',
        `Each entry is the median of ${repetitions} trial medians in milliseconds, followed by the difference from the reference.`,
        'Positive differences mean more time. An asterisk marks inconsistent directions across paired repetitions.',
        'Missing or failed trials make that comparison inconclusive.', '');
    table(['Input', 'Workload', 'Path', 'Drawing', 'Snapshot', 'Input acceptance', 'Scroll']);
    for (const trace of traces) {
        const paired = new Map();
        for (const config of configs) {
            const group = trials.filter(t => t.trace === trace && t.config === config)
                .sort((a, b) => a.repetition - b.repetition);
            if (group.length === repetitions && group.every((t, i) => !t.error && t.data && t.repetition === i + 1))
                paired.set(config, group);
        }
        for (const phase of workloads) {
            function samples(config, key) {
                return (paired.get(config) ?? [])
                    .map(t => t.data[phase].active[key]).filter(a => a.length).map(median);
            }
            for (const config of configs) {
                const deltas = ['Draw', 'Snapshot', 'Accept', 'Scroll'].map(key => {
                    const a = samples(config, key), b = samples('reference', key);
                    if (a.length !== repetitions || b.length !== repetitions) return '–';
                    const center = median(a);
                    if (config === 'reference') return fixed(center);
                    const delta = center - median(b);
                    const noisy = a.some((value, i) => Math.sign(value - b[i]) !== Math.sign(delta));
                    return fixed(center) + ' (' + (delta > 0 ? '+' : '') + fixed(delta) + ')' + (noisy ? '∗' : '');
                });
                row(trace, phase, config, ...deltas);
            }
        }
    }
    lines.push('', '## Correctness and peak memory', '',
        'Runs count WPF text submissions on a full 120 × 40 ASCII screen. Hits and builds cover the first drawing after one warm scroll. Memory is in MiB. EOF measures finalization in milliseconds.', '');
    table(['Trial', 'Input', 'Repeat', 'Path', 'Result', 'Runs', 'Hits', 'Builds', 'Layout', 'Working set', 'EOF']);
    for (const [index, trial] of trials.entries()) {
        const d = trial.error ? null : trial.data;
        row(index + 1, trial.trace, trial.repetition, trial.config, trial.error ? 'Failed' : 'Passed',
            ...(d ? [d.fullRuns, d.warmHits, d.warmBuilds, mib(d.peakLayout), mib(d.PeakWorkingSet64), fixed(d.eofMs)] : Array(6).fill('–')));
    }
    for (const [index, trial] of trials.entries()) {
        if (trial.error) lines.push('', 'Trial ' + (index + 1) + ' failed. ' + trial.error.split('\n')[0]);
    }
    lines.push('', '## Tail freshness', '',
        'Byte positions are cumulative. Before End, the required position is the search request.', '');
    table(['Trial', 'Observation', 'Stale drawings', 'Tail changed', 'Required bytes', 'Rendered bytes']);
    for (const [index, trial] of trials.entries()) {
        if (trial.error) continue;
        const {follow, browse} = trial.data;
        for (const [label, point] of [['Follow settled', follow.tailAtSettlement],
            ['Before End', browse.tailBeforeEnd], ['Browse settled', browse.tailAtSettlement]])
            row(index + 1, label, point.StaleDrawings, point.Changed, point.RequiredBytes, point.RenderedBytes);
    }
    lines.push('', '## Scroll freshness', '',
        'The minimum byte margin covers all row, page, search and end visits. It subtracts bytes received at request time from bytes received before capture.',
        'Every pending refresh requires a replacement snapshot. Search must survive fresh output before returning.', '');
    table(['Trial', 'Visits', 'Minimum margin', 'Pending', 'Pending replaced', 'Search retained', 'Checkpoints']);
    for (const [index, trial] of trials.entries()) {
        const d = trial.data;
        if (trial.error) continue;
        const pending = d.scrollEvidence.filter(e => e.Pending);
        row(index + 1, d.scrollEvidence.length, Math.min(...d.scrollEvidence.map(e => e.RenderedBytes - e.RequestedBytes)),
            pending.length, pending.filter(e => e.Replaced).length,
            d.searchSurvived, d.checkpoints.length);
    }
    for (const phase of workloads) {
        lines.push('', '## ' + (phase === 'follow' ? 'Following output' : 'Browsing history'), '',
            'Each timing cell gives sample count / median / nearest-rank p95 / maximum in milliseconds. Zero means no samples.',
            'The drain interval ends when the terminal has received all offered bytes and the tail has drawn the completion marker.', '');
        table(['Trial', 'Interval', 'Drawing', 'Snapshot', 'Input acceptance', 'Scroll']);
        function each(write) {
            for (const [index, trial] of trials.entries()) {
                if (trial.error) continue;
                const workload = trial.data[phase];
                for (const interval of ['active', 'drain']) write(index + 1, interval, workload[interval], workload);
            }
        }
        each((id, part, p) => row(id, part, ...[p.Draw, p.Snapshot, p.Accept, p.Scroll].map(distribution)));
        lines.push('', 'The active interval ends at the last completed write. Delta is the signed difference from the scheduled duration, in milliseconds.', '');
        table(['Trial', 'Scheduled ms', 'Last write ms', 'Delta ms']);
        each((id, part, p, w) => {
            if (part === 'active') row(id, w.durationMs, fixed(w.lastWriteMs), fixed(w.writeDeltaMs));
        });
        lines.push('', 'CPU and GC pauses are in milliseconds. Allocation is in MiB. Background CPU excludes the test process. Rates are bytes per second. A dash means unavailable or inapplicable.', '');
        table(['Trial', 'Interval', 'ms', 'Offered/s', 'Received/s', 'Bytes', 'CPU', 'Other CPU %', 'Allocation', 'GC', 'Runs', 'Grouped cells', 'Hits', 'Builds']);
        each((id, part, p, w) => row(id, part, fixed(p.ElapsedMs), part === 'active' ? fixed(w.offeredBytesPerSecond) : '–',
            fixed(p.BytesPerSecond), p.Bytes, fixed(p.CpuMs), fixed(p.BackgroundCpuPercent), mib(p.Allocated), fixed(p.GcMs),
            p.TextRuns, p.GroupedCells, p.ReusedRows, p.RebuiltRows));
    }
    fs.writeFileSync(output, lines.join('\n') + '\n');
    return trials;
};
if (require.main === module) {
    const checked = module.exports(JSON.parse(fs.readFileSync(process.argv[2])), process.argv[3]);
    if (checked.some(t => t.error) || checked.length !== traces.length * configs.length * repetitions)
        process.exitCode = 1;
}
