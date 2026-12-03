from pathlib import Path

import pytest

from tradutor.__main__ import main

RAIZ = Path(__file__).resolve().parent.parent


@pytest.mark.gpu  # importa faster-whisper/onnxruntime com CUDA
def test_modelo_ausente_da_mensagem_clara(tmp_path, monkeypatch, capsys):
    monkeypatch.setenv("HF_HUB_OFFLINE", "1")
    texto = (RAIZ / "config.toml").read_text(encoding="utf-8")
    texto = texto.replace('modelo_whisper = "medium"', 'modelo_whisper = "modelo-que-nao-existe"')
    texto = texto.replace('arquivo = "glossario.toml"', f'arquivo = "{(RAIZ / "glossario.toml").as_posix()}"')
    cfg = tmp_path / "config.toml"
    cfg.write_text(texto, encoding="utf-8")

    codigo = main(["--config", str(cfg), "--wav", str(RAIZ / "tests/fixtures/pt_curta.wav"), "--sem-audio"])

    assert codigo == 1
    saida = capsys.readouterr().out
    assert "Não consegui carregar os modelos" in saida and "baixar_modelos.ps1" in saida
