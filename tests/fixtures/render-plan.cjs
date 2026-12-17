'use strict';

const inputs = {
    cycle: {generator: 'generate-workload.cjs', suffix: ''},
    mixed: {generator: 'generate-mixed-render.cjs', suffix: '.bin'}
};
const paths = require('./render-paths.json');
module.exports = {inputs, traces: Object.keys(inputs), paths, configs: Object.keys(paths), repetitions: 3};
