"""Leitura e validação do config.toml."""

import os
import tomllib
from dataclasses import dataclass
from pathlib import Path


class ErroConfig(Exception):
    pass


@dataclass(frozen=True)
class Config:
    tecla: str
    modo: int
    entrada: str
    cable: str
    fone: str
    volume_cable: float
    volume_fone: float
    modelo_whisper: str
    modelo_whisper_modo3: str
    compute_type: str
    beam_size: int
    arquivo_kokoro: Path
    arquivo_vozes: Path
    voz: str
    velocidade: float
    dispositivo_voz: str
    pasta_marian: Path
    duracao_minima_s: float
    duracao_maxima_s: float
    limite_sem_fala: float
    arquivo_glossario: Path
    so_com_jogo_em_foco: bool = True
    processo_jogo: str = "ROB RUN.exe"


def _caminho(valor: str, base: Path) -> Path:
    p = Path(os.path.expandvars(valor))
    return p if p.is_absolute() else base / p


def carregar_config(caminho: Path) -> Config:
    caminho = Path(caminho)
    base = caminho.resolve().parent
    try:
        with open(caminho, "rb") as f:
            d = tomllib.load(f)
        c = Config(
            tecla=str(d["geral"]["tecla"]),
            modo=int(d["geral"]["modo"]),
            entrada=str(d["dispositivos"]["entrada"]),
            cable=str(d["dispositivos"]["cable"]),
            fone=str(d["dispositivos"]["fone"]),
            volume_cable=float(d["volumes"]["cable"]),
            volume_fone=float(d["volumes"]["fone"]),
            modelo_whisper=str(d["reconhecimento"]["modelo_whisper"]),
            modelo_whisper_modo3=str(d["reconhecimento"]["modelo_whisper_modo3"]),
            compute_type=str(d["reconhecimento"]["compute_type"]),
            beam_size=int(d["reconhecimento"]["beam_size"]),
            arquivo_kokoro=_caminho(d["voz"]["arquivo_kokoro"], base),
            arquivo_vozes=_caminho(d["voz"]["arquivo_vozes"], base),
            voz=str(d["voz"]["voz"]),
            velocidade=float(d["voz"]["velocidade"]),
            dispositivo_voz=str(d["voz"]["dispositivo"]),
            pasta_marian=_caminho(d["traducao"]["pasta_marian"], base),
            duracao_minima_s=float(d["filtros"]["duracao_minima_s"]),
            duracao_maxima_s=float(d["filtros"]["duracao_maxima_s"]),
            limite_sem_fala=float(d["filtros"]["limite_sem_fala"]),
            arquivo_glossario=_caminho(d["glossario"]["arquivo"], base),
            so_com_jogo_em_foco=bool(d["geral"].get("so_com_jogo_em_foco", True)),
            processo_jogo=str(d["geral"].get("processo_jogo", "ROB RUN.exe")),
        )
    except KeyError as e:
        raise ErroConfig(f"Falta a opção {e} no {caminho.name}") from e
    except (tomllib.TOMLDecodeError, ValueError) as e:
        raise ErroConfig(f"{caminho.name} inválido: {e}") from e

    if c.dispositivo_voz not in ("cuda", "cpu"):
        raise ErroConfig(f"voz.dispositivo deve ser \"cuda\" ou \"cpu\" (veio {c.dispositivo_voz!r})")
    if c.modo not in (1, 3):
        raise ErroConfig(f"modo deve ser 1 ou 3 (veio {c.modo})")
    for nome, v in (("cable", c.volume_cable), ("fone", c.volume_fone)):
        if not 0.0 <= v <= 1.0:
            raise ErroConfig(f"volume do {nome} deve estar entre 0 e 1 (veio {v})")
    if not c.cable.strip():
        raise ErroConfig("dispositivos.cable não pode ficar vazio: é por onde a voz chega ao jogo")
    return c
