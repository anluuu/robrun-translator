"""Descobre se o jogo está em primeiro plano sem abrir handle no processo do jogo.

O anti-cheat (EasyAntiCheat) vigia quem abre handles para o jogo. Aqui usamos só:
- o PID dono da janela em foco (GetForegroundWindow + GetWindowThreadProcessId), e
- a lista de nomes de processos do Windows (CreateToolhelp32Snapshot).
Nenhuma das duas abre o processo do jogo.
"""

import ctypes
from ctypes import wintypes

TH32CS_SNAPPROCESS = 0x00000002
INVALID_HANDLE_VALUE = wintypes.HANDLE(-1).value


class _PROCESSENTRY32W(ctypes.Structure):
    _fields_ = [
        ("dwSize", wintypes.DWORD),
        ("cntUsage", wintypes.DWORD),
        ("th32ProcessID", wintypes.DWORD),
        ("th32DefaultHeapID", ctypes.c_size_t),
        ("th32ModuleID", wintypes.DWORD),
        ("cntThreads", wintypes.DWORD),
        ("th32ParentProcessID", wintypes.DWORD),
        ("pcPriClassBase", ctypes.c_long),
        ("dwFlags", wintypes.DWORD),
        ("szExeFile", ctypes.c_wchar * 260),
    ]


_user32 = ctypes.WinDLL("user32", use_last_error=True)
_kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
_user32.GetForegroundWindow.restype = wintypes.HWND
_user32.GetWindowThreadProcessId.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.DWORD)]
_kernel32.CreateToolhelp32Snapshot.restype = wintypes.HANDLE
_kernel32.CreateToolhelp32Snapshot.argtypes = [wintypes.DWORD, wintypes.DWORD]
_kernel32.Process32FirstW.argtypes = [wintypes.HANDLE, ctypes.POINTER(_PROCESSENTRY32W)]
_kernel32.Process32NextW.argtypes = [wintypes.HANDLE, ctypes.POINTER(_PROCESSENTRY32W)]
_kernel32.CloseHandle.argtypes = [wintypes.HANDLE]


def pid_da_janela_em_foco() -> int | None:
    hwnd = _user32.GetForegroundWindow()
    if not hwnd:
        return None
    pid = wintypes.DWORD(0)
    _user32.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
    return pid.value or None


def processos_por_nome() -> dict[int, str]:
    snap = _kernel32.CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)
    if snap == INVALID_HANDLE_VALUE:
        return {}
    try:
        entrada = _PROCESSENTRY32W()
        entrada.dwSize = ctypes.sizeof(entrada)
        nomes: dict[int, str] = {}
        ok = _kernel32.Process32FirstW(snap, ctypes.byref(entrada))
        while ok:
            nomes[entrada.th32ProcessID] = entrada.szExeFile
            ok = _kernel32.Process32NextW(snap, ctypes.byref(entrada))
        return nomes
    finally:
        _kernel32.CloseHandle(snap)


def jogo_em_foco(pid_foco: int | None, processos: dict[int, str], nome_jogo: str) -> bool:
    if pid_foco is None:
        return False
    return processos.get(pid_foco, "").lower() == nome_jogo.lower()


def verificador_de_foco(nome_jogo: str):
    """Devolve uma função sem argumentos que diz se o jogo está em foco agora."""
    return lambda: jogo_em_foco(pid_da_janela_em_foco(), processos_por_nome(), nome_jogo)
