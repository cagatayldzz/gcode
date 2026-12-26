#!/usr/bin/env python3
"""Summarize GPU execution and on-screen time of one process from tables exported out of a Metal System Trace.

Usage: gpu-times.py PID TOC.xml SUMMARY.txt SECONDS GPU_INTERVALS.xml DISPLAYED_SURFACES.xml

Only what began inside the measured window of the run is counted: the summary names the moment it began.

Only figures are printed: a trace also names every other program that drew while it was recorded.
"""

import datetime
import sys
import xml.etree.ElementTree as ElementTree


def rows(path):
    """Yield each row as {column: element}, following the references an export uses for repeated values."""
    known = {}
    root = ElementTree.parse(path).getroot()
    schema = root.find(".//schema")
    if schema is None:
        return
    columns = [column.findtext("mnemonic") for column in schema.findall("col")]
    for row in root.iter("row"):
        for element in row.iter():
            if "id" in element.attrib:
                known[element.attrib["id"]] = element
        yield {name: known.get(value.attrib.get("ref"), value) for name, value in zip(columns, row)}


def number(element):
    """The raw value of an element, or None for an empty cell."""
    return int(element.text) if element is not None and element.text else None


def window(toc_path, summary_path, seconds):
    """The measured window as nanoseconds since the trace began."""
    recorded = ElementTree.parse(toc_path).getroot().findtext(".//summary/start-date")
    began = None
    with open(summary_path, encoding="utf-8") as summary:
        for line in summary:
            if line.startswith("window began (Unix seconds):"):
                began = float(line.split(":")[1])
    if recorded is None or began is None:
        sys.exit("the trace or the summary does not say when it began")
    first = (began - datetime.datetime.fromisoformat(recorded).timestamp()) * 1e9
    return first, first + float(seconds) * 1e9


def spread(name, values):
    """One line with the median, 95th and 99th percentile and maximum, in milliseconds."""
    if not values:
        return f"{name} ms: no samples"
    values = sorted(values)

    def at(percent):
        return values[max(0, -(-len(values) * percent // 100) - 1)] / 1e6

    return f"{name} ms: p50 {at(50):.2f}, p95 {at(95):.2f}, p99 {at(99):.2f}, max {values[-1] / 1e6:.2f} ({len(values)} samples)"


def main():
    pid, toc_path, summary_path, seconds, gpu_path, display_path = sys.argv[1:]
    own = f"({pid})"
    first_shown, last_shown = window(toc_path, summary_path, seconds)

    # A submission runs as several intervals (vertex, fragment); together they are the GPU work of one frame.
    work, waits = {}, {}
    for row in rows(gpu_path):
        process = row.get("process")
        if process is None or own not in process.attrib.get("fmt", ""):
            continue
        submission = number(row.get("gpu-submission-id"))
        start, duration, wait = number(row.get("start")), number(row.get("duration")), number(row.get("start-latency"))
        if None in (submission, start, duration) or not first_shown <= start < last_shown:
            continue
        work.setdefault(submission, []).append((start, start + duration))
        if wait is not None:
            waits[submission] = max(waits.get(submission, 0), wait)

    busy = []
    for spans in work.values():
        total, end = 0, 0
        for first, last in sorted(spans):
            total += max(0, last - max(first, end))
            end = max(end, last)
        busy.append(total)

    shown = []
    for row in rows(display_path):
        label = row.get("event-label")
        if label is not None and own in label.attrib.get("fmt", ""):
            start, duration = number(row.get("start")), number(row.get("duration"))
            if None not in (start, duration) and first_shown <= start < last_shown:
                shown.append(duration)

    print(spread("GPU execution per submission", busy))
    print(spread("CPU to GPU start", list(waits.values())))
    print(spread("surface on screen", shown))


if __name__ == "__main__":
    main()
