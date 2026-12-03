"""Filtros que evitam mandar lixo para o jogo."""

import re

SEMPRE_DESCARTAR = {
    "thanks for watching",
    "thank you for watching",
    "subtitles by the amaraorg community",
    "legendas pela comunidade amaraorg",
    "obrigado por assistir",
}
SUSPEITAS = {"thank you", "thanks", "obrigado", "you", "bye", "tchau"}
PROB_SUSPEITA = 0.3


def _normalizar(texto: str) -> str:
    sem_pontuacao = re.sub(r"[^\w\s]", "", texto.lower())
    return " ".join(sem_pontuacao.split())


def curto_demais(duracao_s: float, minimo: float) -> bool:
    return duracao_s < minimo


def motivo_descarte(texto: str, prob_sem_fala: float, limite: float) -> str | None:
    norm = _normalizar(texto)
    if not norm:
        return "vazio"
    if norm in SEMPRE_DESCARTAR:
        return "alucinacao"
    if norm in SUSPEITAS and prob_sem_fala >= PROB_SUSPEITA:
        return "alucinacao"
    if prob_sem_fala >= limite:
        return "sem_fala"
    return None
