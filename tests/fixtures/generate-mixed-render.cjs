'use strict';
const fs = require('node:fs');
const labels = ['接続', '検証', '応答', '転送', '確認', '状態', '試験'];
let state = 313;
function next(n) {
    state = (Math.imul(1664525, state) + 1013904223) >>> 0;
    return (state >>> 8) % n;
}
const lines = [];
for (let row = 0; row < 4096; row++) {
    const prefix = row % 7 ? 'INFO' : 'ERROR';
    let line = row % 3 ? '' : 'pending...\r';
    line += prefix + ' ' + row.toString(16).padStart(4, '0') + ' ';
    for (let i = 0; i < 7; i++) {
        line += '\x1b[' + (31 + next(7)) + ';' + (40 + next(6)) + 'm';
        line += labels[next(labels.length)] + ' ' + next(999).toString().padStart(3, '0');
        line += next(2) ? 'e\u0301 ' : '界 ';
    }
    lines.push(line + '\x1b[0m\r\n');
}
const mixed = Buffer.from(lines.join(''), 'utf8');
module.exports = mixed;
if (require.main === module) fs.writeFileSync(process.argv[2], mixed);
