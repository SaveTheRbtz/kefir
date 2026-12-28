"""Integrate checker dispatches from a complete KEFIR_TIMELINE recording.

Run occupancy.py switches.txt cases.json. The JSON names the suite start and
end in QPC ticks, trace_lost, buffers_lost, gaps, and a cases array containing
the name, pid, start and end of each checker. Include cpu_count, matched and
switches to cross-check the topology and event counts against the collector.

Capacity gaps include time spent on other processes. ReadyThread events alone
cannot establish that a checker could have used a particular CPU.
"""

import argparse
from collections import Counter
import json
from pathlib import Path


def require(condition, message):
    if not condition:
        raise ValueError(message)


def integer(obj, key):
    require(isinstance(obj, dict), "Expected object")
    value = obj.get(key)
    require(type(value) is int and 0 <= value < 1 << 64, f"Invalid or missing {key}")
    return value


def check_count(obj, key, actual):
    if key in obj:
        require(integer(obj, key) == actual, f"Inconsistent {key}")


def read_trace(info, lines):
    for key in ("trace_lost", "buffers_lost", "gaps"):
        require(integer(info, key) == 0, f"Trace loss reported in {key}")
    start, end = integer(info, "start"), integer(info, "end")
    cases = info.get("cases")
    require(isinstance(cases, list) and cases, "Missing checker cases")
    check_count(info, "matched", len(cases))
    targets = {}
    names = set()
    for case in cases:
        pid, lo, hi = (integer(case, k) for k in ("pid", "start", "end"))
        name = case.get("name")
        require(isinstance(name, str) and name and name not in names, "Invalid or duplicate name")
        names.add(name)
        require(pid and start <= lo < hi <= end, f"Invalid target for {name}")
        require((pid, lo, hi) not in targets, f"Duplicate target for {name}")
        targets[pid, lo, hi] = case

    # Each P block has its own TID lifetimes. The collector can emit blocks
    # in any order, including reuses of a PID at different times.
    lines = iter(lines)
    header = next(lines, "").split()
    require(len(header) == 2 and header[0] == "QPC" and header[1].isdecimal(), "Invalid QPC")
    hz = int(header[1])
    require(0 < hz < 1 << 64, "Invalid QPC frequency")
    cores, owner, edges, active = [], {}, [], {}
    service = Counter()
    switches = 0
    case = None
    for line in lines:
        row = line.split()
        require(row and all(v.isdecimal() for v in row[1:]), "Malformed event")
        kind, fields = row[0], tuple(map(int, row[1:]))
        if kind == "C":
            require(case is None and fields, "Invalid topology")
            for cpu in fields:
                require(cpu not in owner, "Duplicate logical CPU")
                owner[cpu] = len(cores)
            cores.append(fields)
            continue
        if kind in ("P", "complete"):
            if case is not None:
                require(not active and service[name] > 0, f"Incomplete dispatches for {name}")
                check_count(case, "switches", switches - before)
            if kind == "complete":
                require(not fields and not targets and next(lines, None) is None, "Incomplete or extra data")
                break
            require(cores and fields in targets, "Missing topology or unexpected target")
            case = targets.pop(fields)
            name, before = case["name"], switches
            _, previous, limit = fields
            continue
        require(case is not None and kind in ("I", "O", "R") and len(fields) == 5, "Invalid event")
        tick, tid, cpu, state, reason = fields
        require(previous <= tick <= limit, f"Out-of-order or out-of-bounds event for {name}")
        require(tid and cpu in owner and max(state, reason) < 256, f"Invalid thread or CPU for {name}")
        previous = tick
        if kind == "I":
            require(tid not in active, f"Duplicate dispatch in {name}")
            active[tid] = tick, cpu
        elif kind == "O":
            require(tid in active and active[tid][1] == cpu, f"Unmatched switch in {name}")
            on, _ = active.pop(tid)
            switches += 1
            service[name] += tick - on
            if on < tick:
                edges.extend(((on, 1, cpu, tid), (tick, -1, cpu, tid)))
    else:
        raise ValueError("Missing complete marker")
    check_count(info, "switches", switches)
    check_count(info, "cpu_count", len(owner))
    return hz, cores, owner, edges, switches, service


def analyze(info, lines):
    hz, cores, owner, edges, switches, service = read_trace(info, lines)
    start, end = info["start"], info["end"]
    duration = end - start
    # Half-open dispatches. Switch-outs at a tick precede all switch-ins
    # at that tick, including a handoff between two different processes.
    active, concurrency, physical = {}, Counter(), Counter()
    running = set()
    busy = dict.fromkeys(owner, 0)
    siblings = Counter()
    core_times = [Counter() for _ in cores]
    last = [start] * len(cores)
    previous = start
    edges.sort()
    for tick, change, cpu, tid in edges:
        concurrency[len(active)] += tick - previous
        physical[len(siblings)] += tick - previous
        previous = tick
        core = owner[cpu]
        core_times[core][siblings[core]] += tick - last[core]
        last[core] = tick
        if change > 0:
            require(cpu not in active, f"Overlapping dispatches on CPU {cpu}")
            require(tid not in running, f"Overlapping dispatches of thread {tid}")
            active[cpu] = tick
            running.add(tid)
            siblings[core] += 1
        else:
            busy[cpu] += tick - active.pop(cpu)
            running.remove(tid)
            siblings[core] -= 1
            if not siblings[core]:
                del siblings[core]
    concurrency[0] += end - previous
    physical[0] += end - previous
    for i, times in enumerate(core_times):
        times[0] += end - last[i]

    def seconds(times):
        return {n: ticks / hz for n, ticks in sorted(times.items()) if ticks}

    def occupied(ticks):
        return dict(busy_s=ticks / hz, occupancy_pct=100 * ticks / duration,
                    capacity_gap_s=(duration - ticks) / hz)

    def capacity(count, ticks):
        return dict(count=count, mean_busy=ticks / duration,
                    occupancy_pct=100 * ticks / (duration * count),
                    capacity_gap_s=(duration * count - ticks) / hz)

    # Physical busy time is the union of the siblings' dispatch intervals.
    by_core = []
    for cpus, times in zip(cores, core_times):
        by_core.append(dict(cpus=list(cpus), **occupied(duration - times[0]),
                            time_at_concurrency_s=seconds(times)))
    return dict(qpc_hz=hz, wall_s=duration / hz, switches=switches,
                scheduled_s=sum(busy.values()) / hz, case_cpu_s=seconds(service),
                logical=capacity(len(owner), sum(busy.values())),
                physical=capacity(len(cores), sum(duration - t[0] for t in core_times)),
                time_at_concurrency_s=seconds(concurrency),
                time_at_active_cores_s=seconds(physical),
                by_cpu={cpu: occupied(busy[cpu]) for cpu in sorted(busy)},
                by_core=by_core)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("switches", type=Path)
    parser.add_argument("cases", type=Path)
    args = parser.parse_args()
    try:
        info = json.loads(args.cases.read_text(encoding="utf-8-sig"))
        with args.switches.open(encoding="ascii") as rows:
            print(json.dumps(analyze(info, rows), indent=2))
    except (ValueError, OSError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    main()
