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
        // QV4 Set insertion and lookup become costly on large projections.
        // Keys are strings, including arbitrary application and history IDs.
        const wanted = Object.create(null);
        for (const key of keys) wanted[key] = true;
        const current = projectedKeys.slice();
        // Emit one removal per contiguous range when filtering or switching tabs.
        for (let end = current.length; end > 0;) {
            let start = end;
            while (start > 0 && !wanted[current[start - 1]])
                --start;
            if (start < end) {
                remove(start, end - start);
                current.splice(start, end - start);
            }
            end = start - 1;
        }
        // A cleared filter can restore thousands of keys before a retained
        // delegate. Insert each missing range in one model notification.
        const retained = Object.create(null);
        for (const key of current) retained[key] = true;
        let cursor = 0;
        for (let i = 0; i < keys.length; ++i) {
            if (current[cursor] === keys[i]) {
                ++cursor;
                continue;
            }
            if (!retained[keys[i]]) {
                let end = i + 1;
                while (end < keys.length && !retained[keys[end]]) ++end;
                const added = keys.slice(i, end);
                insert(i, added.map(entryKey => ({ entryKey })));
                if (end === keys.length) break;
                i = end - 1;
                continue;
            }
            const found = current.indexOf(keys[i], cursor + 1);
            if (found < 0) {
                insert(i, { entryKey: keys[i] });
                continue;
            }
            move(i + found - cursor, i, 1);
            current.splice(found, 1);
        }
        projectedKeys = keys;
    }
}
