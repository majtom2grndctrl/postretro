"""Validating a playback record before the join reads it."""

from .common import DRAINS, ReduceError, is_int, is_number


def validate_record(record):
    """(header, rows) of a record whose rows carry what the join reads.

    Raises ReduceError naming the row index and field, so a malformed record
    exits 2 rather than failing midway through the join.
    """
    if not isinstance(record, dict):
        raise ReduceError("the record's top level is not a JSON object")
    header = record.get("header")
    if header is not None and not isinstance(header, dict):
        raise ReduceError("the record's `header` is not an object")
    # Read with `.get`, so each must be an object when present.
    for field in ("cap", "machine"):
        value = (header or {}).get(field)
        if value is not None and not isinstance(value, dict):
            raise ReduceError(f"the record header's `{field}` is not an object ({value!r})")
    rows = record.get("rows")
    if rows is None:
        rows = []
    if not isinstance(rows, list):
        raise ReduceError("the record's `rows` is not a list")
    seen = set()
    for index, row in enumerate(rows):
        where = f"record row {index}"
        if not isinstance(row, dict):
            raise ReduceError(f"{where} is not an object")
        frame = row.get("frame")
        if not is_int(frame) or frame < 0:
            raise ReduceError(f"{where}: `frame` is not a non-negative integer ({frame!r})")
        if frame in seen:
            raise ReduceError(f"{where}: `frame` {frame} repeats an earlier row's")
        seen.add(frame)
        where = f"{where} (frame {frame})"
        interval = row.get("interval_us")
        if interval is not None and not is_number(interval):
            raise ReduceError(f"{where}: `interval_us` is not a number ({interval!r})")
        if row.get("phase") is not None and not isinstance(row["phase"], str):
            raise ReduceError(f"{where}: `phase` is not a string")
        changes = row.get("changes")
        if changes is not None and not (isinstance(changes, list)
                                        and all(isinstance(c, str) for c in changes)):
            raise ReduceError(f"{where}: `changes` is not a list of strings")
        drain = row.get("drain")
        if drain is not None:
            if not isinstance(drain, dict):
                raise ReduceError(f"{where}: `drain` is not an object")
            for resource in DRAINS:
                items = drain.get(f"{resource}_admitted_items")
                if items is not None and not is_int(items):
                    raise ReduceError(f"{where}: `drain.{resource}_admitted_items` "
                                      "is not an integer")
    return header or {}, rows
