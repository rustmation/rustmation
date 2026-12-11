// Code has one output port. Return the same four ordered buckets in one item.
const [{ left, right }] = items;
const rightById = new Map();
const output = { leftOnly: [], equal: [], changed: [], rightOnly: [] };
for (const row of right) {
    rightById.set(row.id, row);
}
for (const row of left) {
    const match = rightById.get(row.id);
    if (match === undefined) {
        output.leftOnly.push({ row });
    } else {
        rightById.delete(row.id);
        if (row.version === match.version) {
            output.equal.push({ row });
        } else {
            output.changed.push({ left: { row }, right: { row: match } });
        }
    }
}
// Map keeps insertion order; the remaining entries are unmatched right rows.
for (const row of rightById.values()) {
    output.rightOnly.push({ row });
}
return [output];
