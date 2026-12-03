"""Lista e escolhe dispositivos de áudio pelo nome."""

from dataclasses import dataclass
from typing import Literal

ORDEM_API = ["Windows WASAPI", "Windows DirectSound", "MME"]


class DispositivoNaoEncontrado(Exception):
    pass


@dataclass(frozen=True)
class Dispositivo:
    indice: int
    nome: str
    api: str
    entradas: int
    saidas: int
    taxa_padrao: int


def listar_dispositivos() -> list[Dispositivo]:
    import sounddevice as sd

    apis = sd.query_hostapis()
    return [
        Dispositivo(
            indice=i,
            nome=d["name"],
            api=apis[d["hostapi"]]["name"],
            entradas=d["max_input_channels"],
            saidas=d["max_output_channels"],
            taxa_padrao=int(d["default_samplerate"]),
        )
        for i, d in enumerate(sd.query_devices())
    ]


def _prioridade_api(api: str) -> int:
    return ORDEM_API.index(api) if api in ORDEM_API else len(ORDEM_API)


def resolver_dispositivo(
    trecho: str,
    tipo: Literal["entrada", "saida"],
    dispositivos: list[Dispositivo],
    padrao: int | None,
) -> Dispositivo:
    def serve(d: Dispositivo) -> bool:
        return (d.entradas if tipo == "entrada" else d.saidas) > 0

    candidatos = [d for d in dispositivos if serve(d)]
    if not trecho.strip():
        for d in dispositivos:
            if d.indice == padrao:
                return d
        raise DispositivoNaoEncontrado(f"Não achei o dispositivo de {tipo} padrão do Windows.")

    alvo = trecho.lower()
    achados = [d for d in candidatos if alvo in d.nome.lower()]
    if not achados:
        nomes = sorted({d.nome for d in candidatos})
        raise DispositivoNaoEncontrado(
            f"Não achei o dispositivo de {tipo} '{trecho}'. Disponíveis: " + "; ".join(nomes)
        )
    return min(achados, key=lambda d: _prioridade_api(d.api))
