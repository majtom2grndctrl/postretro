"""What each part of the telemetry reducer checks payloads and prints with."""


def is_int(value):
    # bool is an int subclass; it is never a count or a generation.
    return isinstance(value, int) and not isinstance(value, bool)


def is_number(value):
    return isinstance(value, (int, float)) and not isinstance(value, bool)


def check(condition, what):
    if not condition:
        raise TypeError(what)


def check_rows(rows, what, name="name", value="ms", optional_value=False):
    """A list of objects each with a string `name` and a number `value`."""
    check(isinstance(rows, list), f"{what} is not a list")
    for row in rows:
        check(isinstance(row, dict) and isinstance(row.get(name), str), f"{what} row lacks {name}")
        number = row.get(value)
        if not (optional_value and number is None):
            check(is_number(number), f"{what} row {row.get(name)!r} has no numeric {value}")


def fmt_ms(value):
    return "-" if value is None else f"{value:.2f}"


def table(headers, rows, indent="  "):
    cells = [[str(c) for c in row] for row in rows]
    widths = [len(h) for h in headers]
    for row in cells:
        widths = [max(w, len(c)) for w, c in zip(widths, row)]
    out = [indent + "  ".join(h.ljust(w) for h, w in zip(headers, widths)).rstrip()]
    out.append(indent + "  ".join("-" * w for w in widths))
    for row in cells:
        out.append(indent + "  ".join(c.ljust(w) for c, w in zip(row, widths)).rstrip())
    return out
