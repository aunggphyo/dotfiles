pragma ComponentBehavior: Bound
import QtQuick

ListModel {
    id: rows
    // Keep view indexes and delegates alive when a refreshed snapshot has the
    // same keys. Delegates read the current row by key from the owning view.
    function reconcile(keys: var): void {
        const wanted = new Set(keys);
        for (let i = count - 1; i >= 0; --i) {
            if (!wanted.has(get(i).entryKey))
                remove(i);
        }
        for (let i = 0; i < keys.length; ++i) {
            if (i < count && get(i).entryKey === keys[i])
                continue;
            let found = i + 1;
            while (found < count && get(found).entryKey !== keys[i])
                ++found;
            if (found < count)
                move(found, i, 1);
            else if (i === count) {
                append(keys.slice(i).map(entryKey => ({ entryKey })));
                break;
            } else {
                insert(i, { entryKey: keys[i] });
            }
        }
    }
}
