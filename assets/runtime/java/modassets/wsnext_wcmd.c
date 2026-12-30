/*
 * ws-next Windows command helper for Java runtimes (minimal size, no CRT dependencies).
 *
 * Oracle's OJVM (JServer VM) runs in session 0 and launches processes without
 * CREATE_NO_WINDOW; cmd.exe then fails to spawn child commands with
 * ERROR_NO_SYSTEM_RESOURCES ("not enough memory resources"), so external commands
 * produce no output. Starting cmd.exe with CREATE_NO_WINDOW fixes child spawning.
 *
 * Modes:
 *   wsnext_wcmd.exe --cmd <command>   run `cmd.exe /d /s /c "<command>"`, capture
 *                                     merged stdout/stderr to this process's stdout
 *   wsnext_wcmd.exe --shell           run interactive `cmd.exe /Q` using inherited
 *                                     std handles (used by interactive_shell)
 */
#include <windows.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static int write_all(HANDLE h, const char *buf, DWORD len) {
    DWORD off = 0;
    while (off < len) {
        DWORD n = 0;
        if (!WriteFile(h, buf + off, len - off, &n, NULL) || n == 0) {
            return -1;
        }
        off += n;
    }
    return 0;
}

static int run_cmd(const wchar_t *command) {
    size_t clen = wcslen(command);
    size_t cap = clen + 64;
    wchar_t *cmdline = (wchar_t *)malloc(cap * sizeof(wchar_t));
    if (!cmdline) {
        return 3;
    }
    _snwprintf(cmdline, cap - 1, L"cmd.exe /d /s /c \"%ls\"", command);
    cmdline[cap - 1] = 0;

    SECURITY_ATTRIBUTES sa;
    ZeroMemory(&sa, sizeof(sa));
    sa.nLength = sizeof(sa);
    sa.bInheritHandle = TRUE;
    HANDLE out_r = NULL, out_w = NULL;
    if (!CreatePipe(&out_r, &out_w, &sa, 0)) {
        free(cmdline);
        return 3;
    }
    SetHandleInformation(out_r, HANDLE_FLAG_INHERIT, 0);

    HANDLE nul = CreateFileW(L"NUL", GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE,
                             &sa, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, NULL);

    STARTUPINFOW si;
    ZeroMemory(&si, sizeof(si));
    si.cb = sizeof(si);
    si.dwFlags = STARTF_USESTDHANDLES;
    si.hStdInput = (nul != INVALID_HANDLE_VALUE) ? nul : GetStdHandle(STD_INPUT_HANDLE);
    si.hStdOutput = out_w;
    si.hStdError = out_w;

    PROCESS_INFORMATION pi;
    ZeroMemory(&pi, sizeof(pi));
    BOOL ok = CreateProcessW(NULL, cmdline, NULL, NULL, TRUE, CREATE_NO_WINDOW,
                             NULL, NULL, &si, &pi);
    DWORD err = GetLastError();
    CloseHandle(out_w);
    if (nul != INVALID_HANDLE_VALUE) {
        CloseHandle(nul);
    }
    free(cmdline);
    if (!ok) {
        char msg[128];
        int n = _snprintf(msg, sizeof(msg), "CreateProcessW failed: %lu\r\n", err);
        if (n > 0) {
            HANDLE hout = GetStdHandle(STD_OUTPUT_HANDLE);
            write_all(hout, msg, (DWORD)n);
        }
        CloseHandle(out_r);
        return 4;
    }

    HANDLE hout = GetStdHandle(STD_OUTPUT_HANDLE);
    char buf[8192];
    DWORD n = 0;
    while (ReadFile(out_r, buf, sizeof(buf), &n, NULL) && n > 0) {
        if (write_all(hout, buf, n) != 0) {
            break;
        }
    }
    WaitForSingleObject(pi.hProcess, INFINITE);
    DWORD code = 0;
    GetExitCodeProcess(pi.hProcess, &code);
    CloseHandle(out_r);
    CloseHandle(pi.hThread);
    CloseHandle(pi.hProcess);
    return (int)code;
}

static int run_shell(void) {
    wchar_t cmdline[] = L"cmd.exe /Q";
    STARTUPINFOW si;
    ZeroMemory(&si, sizeof(si));
    si.cb = sizeof(si);
    si.dwFlags = STARTF_USESTDHANDLES;
    si.hStdInput = GetStdHandle(STD_INPUT_HANDLE);
    si.hStdOutput = GetStdHandle(STD_OUTPUT_HANDLE);
    si.hStdError = GetStdHandle(STD_OUTPUT_HANDLE);

    PROCESS_INFORMATION pi;
    ZeroMemory(&pi, sizeof(pi));
    BOOL ok = CreateProcessW(NULL, cmdline, NULL, NULL, TRUE, CREATE_NO_WINDOW,
                             NULL, NULL, &si, &pi);
    DWORD err = GetLastError();
    if (!ok) {
        char msg[128];
        int n = _snprintf(msg, sizeof(msg), "CreateProcessW failed: %lu\r\n", err);
        if (n > 0) {
            write_all(GetStdHandle(STD_OUTPUT_HANDLE), msg, (DWORD)n);
        }
        return 4;
    }
    WaitForSingleObject(pi.hProcess, INFINITE);
    DWORD code = 0;
    GetExitCodeProcess(pi.hProcess, &code);
    CloseHandle(pi.hThread);
    CloseHandle(pi.hProcess);
    return (int)code;
}

int wmain(int argc, wchar_t **argv) {
    if (argc >= 3 && wcscmp(argv[1], L"--cmd") == 0) {
        return run_cmd(argv[2]);
    }
    if (argc >= 2 && wcscmp(argv[1], L"--shell") == 0) {
        return run_shell();
    }
    return 2;
}
