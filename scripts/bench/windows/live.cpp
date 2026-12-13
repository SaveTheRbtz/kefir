// Short ETW samples of an already-running checker. See live.ps1.
// Record only watched threads and offsets inside the supplied image.
#define NOMINMAX
#include <windows.h>
#include <evntrace.h>
#include <evntcons.h>
#include <objbase.h>
#include <cstdint>
#include <cstdio>
#include <thread>
#include <unordered_set>
#include <vector>

namespace {
using U64 = unsigned long long;
#include "timeline.h"
const GUID thread_events = {
    0x3d6fa8d1, 0xfe05, 0x11d0, {0x9d, 0xda, 0, 0xc0, 0x4f, 0xd7, 0xba, 0x7c}};
const GUID profiles = {
    0xce1dbfb4, 0x137e, 0x4da6, {0x87, 0xb0, 0x3f, 0x59, 0xaa, 0x10, 0x2c, 0xbc}};
U64 base, size;
std::unordered_set<ULONG> watch;
std::vector<Switch> events;
struct Dot {
    U64 time;
    ULONG tid;
    USHORT cpu;
    ULONG offset;
};
std::vector<Dot> dots;
bool changed;
void WINAPI observe(EVENT_RECORD *e) {
    const auto &h = e->EventHeader;
    const auto op = h.EventDescriptor.Opcode;
    const auto words = static_cast<const ULONG *>(e->UserData);
    const U64 tick = h.TimeStamp.QuadPart;
    const auto cpu = e->BufferContext.ProcessorIndex;
    if (h.ProviderId == profiles && op == 46 && e->UserDataLength >= 12 &&
        !(h.Flags & EVENT_HEADER_FLAG_32_BIT_HEADER)) {
        ULONG tid = words[2];
        if (!watch.count(tid))
            return;
        U64 ip;
        memcpy(&ip, e->UserData, sizeof ip);
        if (++recorded <= record_limit)
            dots.push_back(
                {tick, tid, cpu, ip >= base && ip - base < size ? ULONG(ip - base) : 0});
        return;
    }
    if (h.ProviderId != thread_events || e->UserDataLength < 8)
        return;
    if ((op == EVENT_TRACE_TYPE_START || op == EVENT_TRACE_TYPE_END) && watch.count(words[1]))
        changed = true;
    auto add = [&](ULONG tid, char kind, UCHAR state = 0, UCHAR reason = 0) {
        if (watch.count(tid) && ++recorded <= record_limit)
            events.push_back({tick, tid, cpu, kind, state, reason});
    };
    if (op == 50)
        add(words[0], 'R');
    else if (op == 36 && e->UserDataLength >= 16 && h.EventDescriptor.Version >= 2) {
        const auto bytes = static_cast<const UCHAR *>(e->UserData);
        add(words[1], 'O', bytes[14], bytes[12]);
        add(words[0], 'I');
    }
}

struct Session {
    EVENT_TRACE_PROPERTIES p{};
    wchar_t name[128]{};
    TRACEHANDLE id = 0;
    ULONG stop() {
        if (!id)
            return 0;
        auto status = ControlTraceW(id, nullptr, &p, EVENT_TRACE_CONTROL_STOP);
        if (!status)
            id = 0;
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
    ULONG pid, ms, tid;
    if (scanf_s("%lu %lu %llu %llu", &pid, &ms, &base, &size) != 4 || ms < 100 || ms > 30000)
        return error("expected pid duration_ms image-base image-size tids...", 1);
    while (scanf_s("%lu", &tid) == 1)
        watch.insert(tid);
    if (watch.empty())
        return error("no threads", 1);
    Session s;
    swprintf_s(s.name, L"KefirLive-%lu", GetCurrentProcessId());
    auto &p = s.p;
    p.Wnode.BufferSize = sizeof s;
    p.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
    p.Wnode.ClientContext = 1; // QueryPerformanceCounter
    if (CoCreateGuid(&p.Wnode.Guid) != S_OK)
        return error("session GUID", 1);
    p.BufferSize = 64;
    p.MinimumBuffers = 128;
    p.MaximumBuffers = 512;
    p.LoggerNameOffset = offsetof(Session, name);
    p.LogFileMode = EVENT_TRACE_SYSTEM_LOGGER_MODE | EVENT_TRACE_REAL_TIME_MODE;
    p.EnableFlags = EVENT_TRACE_FLAG_PROFILE | EVENT_TRACE_FLAG_THREAD | EVENT_TRACE_FLAG_CSWITCH;
    p.EnableFlags |= EVENT_TRACE_FLAG_DISPATCHER;
    auto rc = StartTraceW(&s.id, s.name, &p);
    if (rc) {
        s.id = 0;
        return error("StartTrace", rc);
    }
    EVENT_TRACE_LOGFILEW stream{};
    stream.LoggerName = s.name;
    stream.ProcessTraceMode = PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD |
                              PROCESS_TRACE_MODE_RAW_TIMESTAMP;
    stream.EventRecordCallback = observe;
    TRACEHANDLE reader = OpenTraceW(&stream);
    if (reader == INVALID_PROCESSTRACE_HANDLE)
        return error("OpenTrace", GetLastError());
    ULONG result = 0;
    std::thread consumer([&]() { result = ProcessTrace(&reader, 1, nullptr, nullptr); });

    LARGE_INTEGER start, end;
    QueryPerformanceCounter(&start);
    Sleep(ms);
    QueryPerformanceCounter(&end);
    rc = s.stop();
    if (rc)
        CloseTrace(reader);
    consumer.join();
    if (!rc)
        CloseTrace(reader);
    if (rc || result)
        return error("stop/consume", rc ? rc : result);
    if (p.EventsLost || p.RealTimeBuffersLost || changed || dots.empty())
        return error("incomplete capture", p.EventsLost + p.RealTimeBuffersLost);
    FILE *f = open_timeline();
    if (!f)
        return error("timeline", 1);
    fprintf(f, "P %lu %lld %lld\n", pid, start.QuadPart, end.QuadPart);
    for (const auto &v : events)
        if (v.time >= U64(start.QuadPart) && v.time <= U64(end.QuadPart))
            fprintf(f, "%c %llu %lu %u %u %u\n", v.kind, v.time, v.tid, v.cpu, v.state, v.reason);
    for (const auto &v : dots)
        if (v.time >= U64(start.QuadPart) && v.time < U64(end.QuadPart))
            fprintf(f, "S %llu %lu %u %lu\n", v.time, v.tid, v.cpu, v.offset);
    fputs("complete\n", f);
    if (ferror(f) || fclose(f))
        return error("write", 1);
    printf("Captured %zu switches and wakes and %zu CPU samples\n", events.size(), dots.size());
    return 0;
}
