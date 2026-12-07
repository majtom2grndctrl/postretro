"""The playback reducer's modules; `tools/playback_trace_reduce.py` is the entry point.

trace_input reads the Metal System Trace export, record validates the playback
record, join joins the two per frame and per run, clock joins the `ioreg`
poll, render writes the text summary. common holds what they share.
"""
