'use strict';
const fs = require('node:fs');
const path = require('node:path');
const {spawnSync} = require('node:child_process');
const {validate} = require('./render-validation.cjs');
const [directory, assembly, dotnet = 'dotnet'] = process.argv.slice(2);
const {inputs, traces, configs, repetitions} = require('./render-plan.cjs');

if (!assembly) {
    validate(JSON.parse(fs.readFileSync(directory)));
    return;
}
fs.mkdirSync(directory, { recursive: true });
function execute(file, args) {
    const run = spawnSync(file, args, {encoding:'utf8', timeout:150000, windowsHide:true});
    if (run.status === 2 && /NOT RUN/.test(run.stdout + run.stderr)) {
        process.stdout.write(run.stdout);
        process.stderr.write(run.stderr);
        process.exit(2);
    }
    if (run.status !== 0) throw new Error(run.error?.message || run.stderr || run.stdout || 'No result');
}
for (const trace of traces) {
    const {generator, suffix} = inputs[trace];
    execute(process.execPath, [path.join(__dirname, generator), path.join(directory, trace + suffix)]);
}
execute(dotnet, [assembly, '--render-check']);
const trials = [];
for (let repetition = 1; repetition <= repetitions; repetition++) {
    for (const trace of traces) {
        const order = (repetition + traces.indexOf(trace)) % 2 ? configs : configs.toReversed();
        for (const config of order) {
            const name = trace + '-' + repetition + '-' + config;
            const report = path.join(directory, name + '.json');
            const trial = {trace, repetition, config};
            trials.push(trial);
            try {
                execute(dotnet, [assembly, '--render-workload', config, path.join(directory, trace + '.bin'), report]);
                trial.data = JSON.parse(fs.readFileSync(report));
                validate(trial.data, config, trace);
                console.log('Measured', name);
            } catch (e) {
                trial.error = e.message;
                console.error('FAIL', name, e.message);
            }
            fs.writeFileSync(path.join(directory, 'trials.json'), JSON.stringify(trials));
        }
    }
}
const checked = require('./summarize-rendering.cjs')(trials, path.join(directory, 'measurements.md'));
fs.writeFileSync(path.join(directory, 'trials.json'), JSON.stringify(checked));
for (const trial of checked) {
    if (trial.error) console.error(trial.trace, trial.config, trial.repetition, trial.error);
}
if (checked.some(t => t.error)) process.exitCode = 1;
