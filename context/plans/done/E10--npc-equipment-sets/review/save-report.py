#!/usr/bin/env python3
"""Save a read-only reviewer's report verbatim from its agent transcript.

Usage: python3 save-report.py <transcript.jsonl> <report.md>
Takes the reviewer's latest hand-back message. If it contains a `==== BEGIN … ====` /
`==== END ====` block, saves that block's body; otherwise saves from the first line that
starts with `# ` (the report heading) to the end. Refuses to write when neither is found.
"""
import json, re, sys

transcript, out = sys.argv[1], sys.argv[2]
msg = None
for line in open(transcript):
    o = json.loads(line)
    c = o.get("message", {}).get("content")
    if isinstance(c, list):
        for x in c:
            if x.get("type") == "tool_use" and x.get("name") == "SubagentHandback":
                msg = x["input"].get("message", msg)
if msg is None:
    sys.exit("no hand-back message found")
m = re.search(r"^=+ ?BEGIN[^\n]*\n(.*?)\n=+ ?END[^\n]*$", msg, re.S | re.M)
if m:
    body = m.group(1)
else:
    m = re.search(r"^# .*", msg, re.S | re.M)
    if not m:
        sys.exit("no report heading found; not writing")
    body = m.group(0)
body = body.strip() + "\n"
open(out, "w").write(body)
print(f"wrote {out}: {len(body.splitlines())} lines; first: {body.splitlines()[0]}")
