"""Glossário de gírias/callouts PT→EN editável pelo usuário."""

import re
import tomllib
from pathlib import Path


class Glossario:
    def __init__(self, termos: dict[str, str]):
        self.termos = dict(termos)
        self._por_chave = {k.lower(): v for k, v in self.termos.items()}
        if self.termos:
            ordenados = sorted(self.termos, key=len, reverse=True)
            alternativas = "|".join(re.escape(t) for t in ordenados)
            self._regex = re.compile(rf"(?<!\w)(?:{alternativas})(?!\w)", re.IGNORECASE)
        else:
            self._regex = None

    def aplicar_pt(self, texto: str) -> str:
        if self._regex is None:
            return texto
        return self._regex.sub(lambda m: self._por_chave[m.group(0).lower()], texto)

    def dica_en(self) -> str | None:
        valores = list(dict.fromkeys(self.termos.values()))
        if not valores:
            return None
        return "Gaming callouts: " + ", ".join(valores)


def carregar_glossario(caminho: Path) -> Glossario:
    with open(caminho, "rb") as f:
        dados = tomllib.load(f)
    return Glossario({str(k): str(v) for k, v in dados.get("termos", {}).items()})
