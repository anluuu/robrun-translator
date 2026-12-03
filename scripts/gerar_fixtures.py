"""Gera os .wav de teste em português (16 kHz mono) com o Kokoro."""

from pathlib import Path

import numpy as np
import soundfile as sf

from tradutor.audio_util import Audio, reamostrar
from tradutor.config import carregar_config
from tradutor.voz import Sintetizador

RAIZ = Path(__file__).resolve().parent.parent
DESTINO = RAIZ / "tests" / "fixtures"

FRASES = {
    "pt_curta.wav": "Tem um inimigo na esquerda.",
    "pt_media.wav": "Ele tá com pouca vida, vamos empurrar agora pela direita.",
    "pt_longa.wav": "Cuidado, tem dois caras escondidos atrás da caixa grande. Espera eu chegar e a gente entra junto.",
}


def main() -> None:
    DESTINO.mkdir(parents=True, exist_ok=True)
    c = carregar_config(RAIZ / "config.toml")
    s = Sintetizador(c.arquivo_kokoro, c.arquivo_vozes, "pm_alex", 1.0)
    for nome, frase in FRASES.items():
        a = reamostrar(s.sintetizar(frase, lang="pt-br"), 16000)
        sf.write(DESTINO / nome, a.amostras, 16000, subtype="PCM_16")
        print(f"{nome}: {a.duracao_s:.2f}s")
    rng = np.random.default_rng(0)
    ruido = Audio((rng.standard_normal(24000) * 0.002).astype(np.float32), 16000)
    sf.write(DESTINO / "silencio.wav", ruido.amostras, 16000, subtype="PCM_16")
    print("silencio.wav: 1.50s")


if __name__ == "__main__":
    main()
