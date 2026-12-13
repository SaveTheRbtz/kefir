// External ETW collector. Build in an x64 developer prompt with
// cl /nologo /O2 /std:c++17 /EHsc instructions.cpp advapi32.lib ole32.lib
// Input after "ready": pid and lower/upper bounds on lifetime (QPC ticks),
// one row per checker. Finish with EOF. No trace or unrelated PID is written.
#define NOMINMAX
#include <windows.h>
#include <evntrace.h>
#include <evntcons.h>
#include <objbase.h>
#include <cstdint>
#include <cstdio>
#include <thread>
#include <unordered_map>
#include <vector>

namespace {
using U64 = unsigned long long;
const GUID thread_events = {0x3d6fa8d1,0xfe05,0x11d0,{0x9d,0xda,0,0xc0,0x4f,0xd7,0xba,0x7c}};
const GUID process_events = {0x3d6fa8d0,0xfe05,0x11d0,{0x9d,0xda,0,0xc0,0x4f,0xd7,0xba,0x7c}};

struct Run {
    U64 start, count = 0, switches = 0, gaps = 0, threads = 0;
};
struct Cpu {
    ULONG incoming = 0;
    U64 counter = 0;
    bool valid = false;
};
std::unordered_map<ULONG, std::vector<Run>> processes;
std::unordered_map<ULONG, ULONG> owners;
std::vector<Cpu> cpus;
U64 switches, readings;

// ProcessTrace merges the per-processor streams by timestamp. The CPU on
// which a thread runs can change at every dispatch. Subtract on that CPU
// only, then charge the interval to the outgoing thread.
void WINAPI observe(EVENT_RECORD *e) {
    const auto &h = e->EventHeader;
    const auto op = h.EventDescriptor.Opcode;
    const auto words = static_cast<const ULONG *>(e->UserData);
    if (op == EVENT_TRACE_TYPE_START && h.ProviderId == process_events &&
        e->UserDataLength >= 12) {
        ULONG pid = words[(h.Flags & EVENT_HEADER_FLAG_32_BIT_HEADER) ? 1 : 2];
        processes[pid].push_back({static_cast<U64>(h.TimeStamp.QuadPart)});
    }
    if (h.ProviderId != thread_events || e->UserDataLength < 8) return;
    if (op == EVENT_TRACE_TYPE_START) {
        owners[words[1]] = words[0];
        auto it = processes.find(words[0]);
        if (it != processes.end()) it->second.back().threads++;
    }
    if (op != 36) return; // CSwitch
    ++switches;
    const auto cpu = e->BufferContext.ProcessorIndex;
    if (cpu >= cpus.size()) cpus.resize(cpu + 1);
    auto &prev = cpus[cpu];
    U64 now = 0;
    bool valid = false;
    for (USHORT i = 0; i < e->ExtendedDataCount; ++i) {
        const auto &item = e->ExtendedData[i];
        if (item.ExtType == EVENT_HEADER_EXT_TYPE_PMC_COUNTERS && item.DataSize == sizeof(now)) {
            memcpy(&now, reinterpret_cast<const void *>(item.DataPtr), sizeof(now));
            valid = true;
            readings++;
        }
    }
    const auto old = words[1];
    auto thread = owners.find(old);
    if (thread != owners.end()) {
        auto it = processes.find(thread->second);
        if (it != processes.end()) {
            auto &run = it->second.back();
            if (valid && prev.valid && prev.incoming == old && now >= prev.counter) {
                run.count += now - prev.counter;
                ++run.switches;
            } else {
                ++run.gaps;
            }
        }
    }
    prev = {words[0], now, valid};
}

struct Session {
    EVENT_TRACE_PROPERTIES p{};
    wchar_t name[128]{};
    TRACEHANDLE id = 0;
    ULONG stop() {
        if (!id) return 0;
        auto status = ControlTraceW(id, nullptr, &p, EVENT_TRACE_CONTROL_STOP);
        if (!status) id = 0;
        return status;
    }
    ~Session() { stop(); }
};
int error(const char *what, ULONG code) {
    fprintf(stderr, "%s: %lu\n", what, code);
    return 2;
}
} // namespace

int main() {
    Session s;
    swprintf_s(s.name, L"KefirInstructions-%lu", GetCurrentProcessId());
    auto &p = s.p;
    p.Wnode.BufferSize = sizeof s;
    p.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
    p.Wnode.ClientContext = 1; // QueryPerformanceCounter
    if (CoCreateGuid(&p.Wnode.Guid) != S_OK) return error("session GUID", 1);
    p.BufferSize = 64;
    p.MinimumBuffers = 128;
    p.MaximumBuffers = 512;
    p.LoggerNameOffset = offsetof(Session, name);
    p.LogFileMode = EVENT_TRACE_SYSTEM_LOGGER_MODE | EVENT_TRACE_REAL_TIME_MODE;
    p.EnableFlags = EVENT_TRACE_FLAG_PROCESS | EVENT_TRACE_FLAG_THREAD | EVENT_TRACE_FLAG_CSWITCH;
    auto rc = StartTraceW(&s.id, s.name, &p);
    if (rc) { s.id = 0; return error("StartTrace", rc); }
    ULONG pmc = 25; // InstructionRetired on the 5900X host (wpr -pmcsources)
    CLASSIC_EVENT_ID event{thread_events, 36};
    rc = TraceSetInformation(s.id, TracePmcCounterListInfo, &pmc, sizeof pmc);
    if (rc) return error("counter", rc);
    rc = TraceSetInformation(s.id, TracePmcEventListInfo, &event, sizeof event);
    if (rc) return error("CSwitch", rc);
    EVENT_TRACE_LOGFILEW stream{};
    stream.LoggerName = s.name;
    stream.ProcessTraceMode = PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD |
                              PROCESS_TRACE_MODE_RAW_TIMESTAMP;
    stream.EventRecordCallback = observe;
    TRACEHANDLE reader = OpenTraceW(&stream);
    if (reader == INVALID_PROCESSTRACE_HANDLE) return error("OpenTrace", GetLastError());
    ULONG result = 0;
    std::thread consumer([&]() { result = ProcessTrace(&reader, 1, nullptr, nullptr); });
    puts("ready");
    fflush(stdout);
    struct Target { ULONG pid; U64 low, high; };
    std::vector<Target> targets;
    Target t;
    while (scanf_s("%lu %llu %llu", &t.pid, &t.low, &t.high) == 3) targets.push_back(t);
    rc = s.stop();
    if (rc) CloseTrace(reader);
    consumer.join();
    if (!rc) CloseTrace(reader);
    if (rc || result) return error("stop/consume", rc ? rc : result);
    printf("trace %llu %llu %lu %lu\n", switches, readings, p.EventsLost, p.RealTimeBuffersLost);
    bool ok = !p.EventsLost && !p.RealTimeBuffersLost && readings;
    for (auto target : targets) {
        int matches = 0;
        for (auto &run : processes[target.pid]) {
            if (run.start < target.low || run.start > target.high) continue;
            ++matches;
            printf("%lu %llu %llu %llu %llu\n",target.pid, run.count, run.switches, run.gaps, run.threads);
            if (run.gaps || !run.threads || !run.count) ok = false;
        }
        if (matches != 1) ok = false;
    }
    return ok ? 0 : 1;
}
