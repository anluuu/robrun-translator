"""Mede latência e uso de VRAM/RAM do tradutor. Rode com o Rob Run aberto.

Uso: python scripts/benchmark.py --modo 1 --repeticoes 5 [--loop]
"""

import argparse
import ctypes
import statistics
import threading
import time
from ctypes import wintypes
from pathlib import Path

import numpy as np
import soundfile as sf

from tradutor.audio_util import Audio
from tradutor.config import carregar_config
from tradutor.cuda_dlls import preparar_cuda

RAIZ = Path(__file__).resolve().parent.parent
FIXTURES = RAIZ / "tests" / "fixtures"
FRASES = ["pt_curta.wav", "pt_media.wav", "pt_longa.wav"]
LIMITE_MS = {"pt_curta.wav": 1200, "pt_media.wav": 1200, "pt_longa.wav": 1500}
LIMITE_VRAM_MB = 2500
LIMITE_RAM_MB = 1500


class _Contadores(ctypes.Structure):
    _fields_ = [
        ("cb", wintypes.DWORD),
        ("PageFaultCount", wintypes.DWORD),
        ("PeakWorkingSetSize", ctypes.c_size_t),
        ("WorkingSetSize", ctypes.c_size_t),
        ("QuotaPeakPagedPoolUsage", ctypes.c_size_t),
        ("QuotaPagedPoolUsage", ctypes.c_size_t),
        ("QuotaPeakNonPagedPoolUsage", ctypes.c_size_t),
        ("QuotaNonPagedPoolUsage", ctypes.c_size_t),
        ("PagefileUsage", ctypes.c_size_t),
        ("PeakPagefileUsage", ctypes.c_size_t),
    ]


def ram_mb() -> tuple[float, float]:
    """(uso atual, pico) do processo em MB."""
    k32 = ctypes.WinDLL("kernel32", use_last_error=True)
    k32.GetCurrentProcess.restype = wintypes.HANDLE
    k32.K32GetProcessMemoryInfo.argtypes = [wintypes.HANDLE, ctypes.POINTER(_Contadores), wintypes.DWORD]
    k32.K32GetProcessMemoryInfo.restype = wintypes.BOOL
    c = _Contadores()
    c.cb = ctypes.sizeof(c)
    if not k32.K32GetProcessMemoryInfo(k32.GetCurrentProcess(), ctypes.byref(c), c.cb):
        raise ctypes.WinError(ctypes.get_last_error())
    return c.WorkingSetSize / 2**20, c.PeakWorkingSetSize / 2**20


class MonitorVram:
    def __init__(self):
        import pynvml

        pynvml.nvmlInit()
        self._nvml = pynvml
        self._h = pynvml.nvmlDeviceGetHandleByIndex(0)
        self.pico = self.agora()
        self._parar = threading.Event()
        threading.Thread(target=self._amostrar, daemon=True).start()

    def agora(self) -> float:
        return self._nvml.nvmlDeviceGetMemoryInfo(self._h).used / 2**20

    def _amostrar(self):
        while not self._parar.is_set():
            self.pico = max(self.pico, self.agora())
            time.sleep(0.05)

    def parar(self):
        self._parar.set()


def ler(nome: str) -> Audio:
    dados, taxa = sf.read(FIXTURES / nome, dtype="float32")
    return Audio(np.asarray(dados, np.float32), taxa)


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--modo", type=int, choices=[1, 3], default=1)
    ap.add_argument("--repeticoes", type=int, default=5)
    ap.add_argument("--loop", action="store_true")
    ap.add_argument("--config", type=Path, default=RAIZ / "config.toml")
    args = ap.parse_args()

    cfg = carregar_config(args.config)
    preparar_cuda()
    from tradutor.glossario import carregar_glossario
    from tradutor.reconhecimento import Reconhecedor
    from tradutor.voz import Sintetizador, dividir_trechos

    vram = MonitorVram()
    base = vram.agora()
    modelo = cfg.modelo_whisper if args.modo == 1 else cfg.modelo_whisper_modo3
    print(f"Carregando modo {args.modo}: whisper {modelo} ({cfg.compute_type}, beam {cfg.beam_size}) ...")
    rec = Reconhecedor(modelo, cfg.compute_type, cfg.beam_size)
    sint = Sintetizador(cfg.arquivo_kokoro, cfg.arquivo_vozes, cfg.voz, cfg.velocidade, cfg.dispositivo_voz)
    print(f"Voz em: {sint.provedores[0]}")
    glossario = carregar_glossario(cfg.arquivo_glossario)
    marian = None
    if args.modo == 3:
        from tradutor.traducao import MotorMarian

        marian = MotorMarian(cfg.pasta_marian)
    rec.aquecer()
    sint.aquecer()
    carregado = vram.agora()
    dica = glossario.dica_en()

    def uma_vez(nome: str) -> dict:
        audio = ler(nome)
        t0 = time.perf_counter()
        if args.modo == 1:
            en = rec.traduzir(audio, dica).texto
            t1 = t2 = time.perf_counter()
        else:
            pt = glossario.aplicar_pt(rec.transcrever(audio, None).texto)
            t1 = time.perf_counter()
            en = marian.traduzir_texto(pt)
            t2 = time.perf_counter()
        # Igual ao app: o primeiro trecho já começa a tocar.
        sint.sintetizar(dividir_trechos(en)[0] if en.strip() else "ok")
        t3 = time.perf_counter()
        return {"asr": (t1 - t0) * 1000, "marian": (t2 - t1) * 1000, "tts": (t3 - t2) * 1000,
                "total": (t3 - t0) * 1000, "en": en}

    if args.loop:
        print("Rodando em loop (Ctrl+C para parar). Jogue normalmente e repare no FPS.")
        n = 0
        try:
            while True:
                for nome in FRASES:
                    r = uma_vez(nome)
                    n += 1
                    print(f"[{n}] {nome}: {r['total']:.0f} ms")
        except KeyboardInterrupt:
            pass
        vram.parar()
        print(f"Pico de VRAM acima da base: {vram.pico - base:.0f} MB")
        return

    passou = True
    print(f"\n{'frase':<14}{'asr':>14}{'marian':>14}{'tts':>14}{'total':>16}  limite")
    for nome in FRASES:
        rs = [uma_vez(nome) for _ in range(args.repeticoes)]

        def med_max(k):
            v = [r[k] for r in rs]
            return f"{statistics.median(v):.0f}/{max(v):.0f}"

        maximo = max(r["total"] for r in rs)
        ok = maximo <= LIMITE_MS[nome]
        passou &= ok
        print(f"{nome:<14}{med_max('asr'):>14}{med_max('marian'):>14}{med_max('tts'):>14}{med_max('total'):>16}"
              f"  ≤{LIMITE_MS[nome]} {'OK' if ok else 'FALHOU'}")
        print(f"   → \"{rs[-1]['en']}\"")
    vram.parar()
    delta = vram.pico - base
    ram, ram_pico = ram_mb()
    print("\n(valores em ms: mediana/máximo; total = até o primeiro som)")
    print(f"VRAM: base {base:.0f} MB, após carregar {carregado:.0f} MB, pico {vram.pico:.0f} MB "
          f"→ delta {delta:.0f} MB (limite {LIMITE_VRAM_MB}) {'OK' if delta <= LIMITE_VRAM_MB else 'FALHOU'}")
    print(f"RAM do processo em uso: {ram:.0f} MB (limite {LIMITE_RAM_MB}) {'OK' if ram <= LIMITE_RAM_MB else 'FALHOU'}"
          f" · pico ao carregar os modelos: {ram_pico:.0f} MB")
    passou &= delta <= LIMITE_VRAM_MB and ram <= LIMITE_RAM_MB
    print("\nRESULTADO:", "PASSOU" if passou else "FALHOU")


if __name__ == "__main__":
    main()
