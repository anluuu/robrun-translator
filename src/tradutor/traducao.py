"""Tradutores trocáveis: modo 1 (Whisper direto) e modo 3 (glossário + Marian)."""

from dataclasses import dataclass
from pathlib import Path
from typing import Protocol

from tradutor.audio_util import Audio
from tradutor.glossario import Glossario


@dataclass(frozen=True)
class ResultadoTraducao:
    pt: str | None
    en: str
    texto_reconhecido: str
    prob_sem_fala: float


class Tradutor(Protocol):
    def traduzir(self, audio: Audio) -> ResultadoTraducao: ...


class TradutorDireto:
    """Modo 1: o Whisper ouve português e devolve inglês."""

    def __init__(self, reconhecedor, glossario: Glossario):
        self._rec = reconhecedor
        self._dica = glossario.dica_en()

    def traduzir(self, audio: Audio) -> ResultadoTraducao:
        r = self._rec.traduzir(audio, self._dica)
        return ResultadoTraducao(pt=None, en=r.texto, texto_reconhecido=r.texto, prob_sem_fala=r.prob_sem_fala)


class MotorMarian:
    """Opus-MT (Marian) convertido para CTranslate2, rodando na CPU."""

    def __init__(self, pasta: Path):
        import ctranslate2
        import sentencepiece as spm

        pasta = Path(pasta)
        self._tradutor = ctranslate2.Translator(str(pasta), device="cpu", compute_type="int8")
        self._origem = spm.SentencePieceProcessor(model_file=str(pasta / "source.spm"))
        self._destino = spm.SentencePieceProcessor(model_file=str(pasta / "target.spm"))

    def traduzir_texto(self, texto: str) -> str:
        pedacos = self._origem.encode(texto, out_type=str) + ["</s>"]
        resultado = self._tradutor.translate_batch([pedacos], beam_size=2)
        tokens = [t for t in resultado[0].hypotheses[0] if t != "</s>"]
        return self._destino.decode(tokens)


class TradutorMarian:
    """Modo 3: transcreve em português, aplica o glossário e traduz com Marian."""

    def __init__(self, reconhecedor, glossario: Glossario, marian):
        self._rec = reconhecedor
        self._glossario = glossario
        self._marian = marian

    def traduzir(self, audio: Audio) -> ResultadoTraducao:
        r = self._rec.transcrever(audio, None)
        pt = self._glossario.aplicar_pt(r.texto)
        en = self._marian.traduzir_texto(pt) if pt.strip() else ""
        return ResultadoTraducao(pt=pt, en=en, texto_reconhecido=r.texto, prob_sem_fala=r.prob_sem_fala)
