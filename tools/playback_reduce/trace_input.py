"""Reading an `xctrace export`: table rows, frame marks, GPU intervals and the
table of contents' start date."""

import lzma
import re
import xml.etree.ElementTree as ET
from datetime import datetime
from pathlib import Path

from .common import (
    ALL_ONES, CACHED_TAGS, DRAINS, KIND_LABELS, MARK, OTHER, SCHEMA_NAME, SIGNAL_LABEL,
    SITE_KINDS, UNKNOWN_SITE,
)


def open_table(path):
    path = Path(path)
    if path.name.endswith(".xz"):
        return lzma.open(path, "rb")
    return path.open("rb")


def sniff(path):
    """The schema a table export holds, `toc` for a table of contents, or None."""
    with open_table(path) as handle:
        # The schema element sits in the export's first lines; 16 KB clears a
        # long header without inflating a whole multi-GB table.
        head = handle.read(16384).decode("utf-8", errors="replace")
    if "<trace-toc" in head:
        return "toc"
    match = SCHEMA_NAME.search(head)
    return match.group(1) if match else None


def find_exports(trace_dir):
    """Map schema -> file for the exports in `trace_dir`, plus `toc` if present."""
    found = {}
    for path in sorted(Path(trace_dir).iterdir()):
        if not path.is_file() or not (path.name.endswith(".xml") or path.name.endswith(".xml.xz")):
            continue
        kind = sniff(path)
        if kind is not None and kind not in found:
            found[kind] = path
    return found


def iter_rows(handle):
    """Yield each table row as {mnemonic: (fmt, text) or None}.

    xctrace de-duplicates values: an element with `id` defines a value that
    later elements, top-level or nested, name with `ref`. Sentinel cells are
    empty and read None.
    """
    columns = []
    cache = {}
    node = None
    for event, el in ET.iterparse(handle, events=("start", "end")):
        if event == "start":
            if el.tag == "node":
                node = el
            continue
        if el.tag == "mnemonic":
            columns.append((el.text or "").strip())
            continue
        if el.tag != "row":
            continue
        values = {}
        for name, cell in zip(columns, el):
            values[name] = cell_value(cell, cache)
        yield values
        if node is not None:
            node.remove(el)
        el.clear()


def cell_value(cell, cache):
    ref = cell.get("ref")
    if ref is not None:
        return cache.get(ref)
    if cell.tag == "sentinel":
        return None
    for sub in cell.iter():
        ident = sub.get("id")
        if ident is not None and sub.tag in CACHED_TAGS:
            cache[ident] = (sub.get("fmt"), (sub.text or "").strip())
    return (cell.get("fmt"), (cell.text or "").strip())


def as_int(value):
    if value is None:
        return None
    try:
        return int(value[1])
    except (TypeError, ValueError):
        return None


def as_label(value):
    if value is None:
        return ""
    return value[0] if value[0] is not None else value[1]


def classify(*labels):
    for label in labels:
        for kind, text in KIND_LABELS:
            if text in label:
                return kind
    return OTHER


def short_label(label):
    return label.split("  (")[0].strip()


def read_marks(handle):
    """Marked encoder rows from a `metal-application-intervals` export.

    A mark's kind is its site when the mark names one, and otherwise the kind
    its command buffer's label (or its own) names. Each mark keeps its command
    buffer row's span, the row's encoding from creation to commit. Only an
    "Encoding" row is a command buffer row when the export has the event-type
    column: the start bounds assume the row lies inside its frame's CPU
    work."""
    parents = {}
    marked = []
    for row in iter_rows(handle):
        label = as_label(row.get("event-label"))
        cmdbuffer = as_int(row.get("cmdbuffer-id"))
        encoder = as_int(row.get("encoder-id"))
        start = as_int(row.get("start"))
        end = None if start is None else start + (as_int(row.get("duration")) or 0)
        encoding = "event-type" not in row or as_label(row["event-type"]) == "Encoding"
        if encoder == ALL_ONES and cmdbuffer is not None and start is not None and encoding:
            parents.setdefault(cmdbuffer, []).append((start, end, label))
        match = MARK.search(label)
        if match is None or start is None:
            continue
        marked.append({
            "frame": int(match.group(1)),
            "site": match.group(2),
            "start": start,
            "end": end,
            "cmdbuffer": cmdbuffer,
            "encoder": encoder,
            "label": label,
        })
    for mark in marked:
        parent = None
        for candidate in parents.get(mark["cmdbuffer"], ()):
            if candidate[0] <= mark["start"]:
                parent = candidate
        parent_label = parent[2] if parent else ""
        mark["buffer_start"] = parent[0] if parent else None
        mark["buffer_end"] = parent[1] if parent else None
        # The site wins over any label: wgpu may have relabelled the buffer.
        if mark["site"]:
            mark["kind"] = SITE_KINDS.get(mark["site"], UNKNOWN_SITE)
        else:
            mark["kind"] = classify(mark["label"], parent_label)
        mark["relabelled"] = SIGNAL_LABEL in parent_label
        mark["command_buffer"] = short_label(parent_label or mark["label"])
    return marked


def read_gpu(handle, encoders, buffers):
    """GPU intervals (start, end, channel) per wanted join key: `("encoder",
    id)` for each wanted encoder id and `("buffer", id)` for each wanted
    command buffer id."""
    out = {}
    for row in iter_rows(handle):
        encoder = as_int(row.get("encoder-id"))
        cmdbuffer = as_int(row.get("cmdbuffer-id"))
        keys = []
        if encoder in encoders:
            keys.append(("encoder", encoder))
        if cmdbuffer in buffers:
            keys.append(("buffer", cmdbuffer))
        if not keys:
            continue
        start = as_int(row.get("start"))
        duration = as_int(row.get("duration"))
        if start is None or duration is None:
            continue
        channel = as_label(row.get("channel-name"))
        for key in keys:
            out.setdefault(key, []).append((start, start + duration, channel))
    return out


def names_encoder(mark):
    """False for a mark on a command buffer row: its id names no encoder."""
    return mark["encoder"] not in (None, ALL_ONES)


def join_key(mark):
    """The GPU rows a mark joins. A drain mark joins its whole command buffer,
    which holds only that drain; any other mark joins its own encoder."""
    if mark["kind"] in DRAINS and mark["cmdbuffer"] is not None:
        return ("buffer", mark["cmdbuffer"])
    return ("encoder", mark["encoder"])


def read_trace(app_path, gpu_path):
    with open_table(app_path) as handle:
        marks = read_marks(handle)
    # The all-ones id names a command buffer, never an encoder, so a mark on
    # a command buffer row joins nothing.
    joined = [m for m in marks if names_encoder(m)]
    encoders = {m["encoder"] for m in joined}
    buffers = {key[1] for key in map(join_key, joined) if key[0] == "buffer"}
    with open_table(gpu_path) as handle:
        gpu = read_gpu(handle, encoders, buffers)
    return marks, gpu


ISO_PARTS = re.compile(
    r"^(\d{4}-\d{2}-\d{2}[T ]\d{2}:\d{2}:\d{2})(?:\.(\d+))?(Z|[+-]\d{2}:?\d{2})?$")


def parse_start_date(text):
    """Epoch seconds of an ISO 8601 date with a UTC offset, or None.

    Python 3.8's `fromisoformat` takes only 3- or 6-digit fractions and a
    `+HH:MM` offset, so a `Z`, a `+HHMM` offset and any other fraction length
    are normalized first. A date with no offset names no instant: None."""
    match = ISO_PARTS.match(text.strip())
    if match is None:
        return None
    base, fraction, offset = match.groups()
    if offset is None:
        return None
    if offset == "Z":
        offset = "+00:00"
    elif ":" not in offset:
        offset = f"{offset[:3]}:{offset[3:]}"
    fraction = "" if fraction is None else "." + (fraction + "000000")[:6]
    try:
        return datetime.fromisoformat(f"{base}{fraction}{offset}").timestamp()
    except ValueError:
        return None


def read_toc_start(path):
    """(epoch seconds, None) for the trace's start date, or (None, why not)."""
    with open_table(path) as handle:
        text = handle.read().decode("utf-8", errors="replace")
    match = re.search(r"<start-date>([^<]+)</start-date>", text)
    if match is None:
        return None, f"the table of contents {path} holds no start date"
    raw = match.group(1).strip()
    start = parse_start_date(raw)
    if start is None:
        return None, (f"the table of contents' start date `{raw}` did not parse "
                      "as an ISO 8601 date with a UTC offset")
    return start, None
