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


def padroes_do_windows() -> tuple[int | None, int | None]:
    """(entrada, saída) padrão segundo o WASAPI — o que o Windows mostra como padrão."""
    import sounddevice as sd

    for api in sd.query_hostapis():
        if api["name"] == "Windows WASAPI":
            ent, sai = api["default_input_device"], api["default_output_device"]
            return (ent if ent >= 0 else None, sai if sai >= 0 else None)
    return (None, None)


def checar_fone_diferente_do_cable(cable: Dispositivo, fone: Dispositivo) -> None:
    """O MME corta nomes em 31 caracteres, então compara pelo prefixo comum."""
    a, b = cable.nome.lower(), fone.nome.lower()
    n = min(len(a), len(b))
    if a[:n] == b[:n]:
        raise DispositivoNaoEncontrado(
            f"O fone está apontando para o mesmo dispositivo do CABLE ('{fone.nome}'). "
            "Coloque o nome do seu fone em dispositivos.fone no config.toml (ex.: \"HyperX\")."
        )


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
