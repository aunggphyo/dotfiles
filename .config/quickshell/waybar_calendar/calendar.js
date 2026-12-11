// Local noon avoids DST transitions around midnight. Date normalizes month/year overflow.
function day(year, month, date) {
  const value = new Date(2000, 0, 1, 12);
  value.setFullYear(year, month, date);
  return value;
}

function same(a, b) {
  return (
    a.getFullYear() === b.getFullYear() &&
    a.getMonth() === b.getMonth() &&
    a.getDate() === b.getDate()
  );
}

function cells(year, month) {
  const offset = (day(year, month, 1).getDay() + 6) % 7;
  return Array.from({ length: 42 }, (_, index) =>
    day(year, month, index - offset + 1),
  );
}
