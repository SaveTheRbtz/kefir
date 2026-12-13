// Optional short diagnostic captures only. Include from instructions.cpp
// with /DKEFIR_TIMELINE. No per-switch storage in the measurement build.
struct Switch {
    U64 time;
    ULONG tid;
    USHORT cpu;
    char kind;
    UCHAR state, reason;
};
U64 recorded;
constexpr U64 record_limit = (128ULL << 20) / sizeof(Switch);

FILE *open_timeline() {
    LARGE_INTEGER freq;
    if (recorded > record_limit || !QueryPerformanceFrequency(&freq)) return nullptr;
    DWORD bytes = 0;
    GetLogicalProcessorInformationEx(RelationProcessorCore, nullptr, &bytes);
    if (!bytes) return nullptr;
    std::vector<BYTE> buffer(bytes);
    using Info = PSYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX;
    if (!GetLogicalProcessorInformationEx(RelationProcessorCore,
            reinterpret_cast<Info>(buffer.data()), &bytes)) return nullptr;
    FILE *file = nullptr;
    if (fopen_s(&file, "switches.txt", "wx") != 0) return nullptr;
    fprintf(file, "QPC %lld\n", freq.QuadPart);
    for (DWORD pos = 0; pos < bytes;) {
        auto info = reinterpret_cast<Info>(buffer.data() + pos);
        const auto &core = info->Processor;
        fputs("C", file);
        for (WORD i = 0; i < core.GroupCount; ++i) {
            const auto &mask = core.GroupMask[i];
            DWORD base = 0;
            for (WORD g = 0; g < mask.Group; ++g) base += GetActiveProcessorCount(g);
            for (DWORD n = 0; n < sizeof(mask.Mask) * 8; ++n)
                if ((mask.Mask >> n) & 1) fprintf(file, " %lu", base + n);
        }
        fputc('\n', file);
        pos += info->Size;
    }
    return file;
}
