pragma ComponentBehavior: Bound
import QtQuick

ListModel {
    id: rows
    property var projectedKeys: []
    // Keep view indexes and delegates alive when a refreshed snapshot has the
    // same keys. Delegates read the current row by key from the owning view.
    function reconcile(keys: var): void {
        if (keys.length === projectedKeys.length && keys.every((key, i) => key === projectedKeys[i]))
            return;
        const wanted = new Set(keys);
        const current = projectedKeys.slice();
        // Emit one removal per contiguous range when filtering or switching tabs.
        for (let end = current.length; end > 0;) {
            let start = end;
            while (start > 0 && !wanted.has(current[start - 1]))
                --start;
            if (start < end) {
                remove(start, end - start);
                current.splice(start, end - start);
            }
            end = start - 1;
        }
        for (let i = 0; i < keys.length; ++i) {
            if (current[i] === keys[i])
                continue;
            const found = current.indexOf(keys[i], i + 1);
            if (found >= 0) {
                move(found, i, 1);
                current.splice(found, 1);
                current.splice(i, 0, keys[i]);
            } else if (i === current.length) {
                append(keys.slice(i).map(entryKey => ({ entryKey })));
                break;
            } else {
                insert(i, { entryKey: keys[i] });
                current.splice(i, 0, keys[i]);
            }
        }
        projectedKeys = keys;
    }
}
