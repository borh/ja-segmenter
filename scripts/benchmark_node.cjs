// Input and output use UTF-16 offsets inside this worker, as exposed by both Node APIs.
const fs = require("node:fs");
const name = process.argv[2];
const documents = JSON.parse(fs.readFileSync(0, "utf8"));
const versions = {node: process.versions.node, icu: process.versions.icu};
let spans;
if (name === "intl-ja") {
    const segmenter = new Intl.Segmenter("ja", {granularity: "sentence"});
    spans = text => Array.from(segmenter.segment(text), s => [s.index, s.index + s.segment.length]);
} else if (name === "sentence-splitter") {
    const splitter = require("sentence-splitter");
    versions[name] = require("sentence-splitter/package.json").version;
    spans = text => splitter.split(text).filter(s => s.type === "Sentence").map(s => s.range);
} else {
    throw new Error("unknown sentence segmenter");
}
function measure(text) {
    const start = process.hrtime.bigint();
    try {
        const result = spans(text);
        return [Number(process.hrtime.bigint() - start), result, null];
    } catch (error) {
        return [Number(process.hrtime.bigint() - start), [], String(error)];
    }
}
documents.forEach(measure);
console.log(JSON.stringify({versions, rows: documents.map(measure)}));
