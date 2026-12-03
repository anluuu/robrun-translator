from pathlib import Path

import pytest

from tradutor.config import ErroConfig, carregar_config

RAIZ = Path(__file__).resolve().parent.parent

CONFIG_MINIMA = """
[geral]
tecla = "t"
modo = {modo}
[dispositivos]
entrada = "fifine"
cable = "{cable}"
fone = ""
[volumes]
cable = 1.0
fone = {volume_fone}
[reconhecimento]
modelo_whisper = "large-v3"
modelo_whisper_modo3 = "large-v3"
compute_type = "int8_float16"
beam_size = 1
[voz]
arquivo_kokoro = "k.onnx"
arquivo_vozes = "v.bin"
voz = "am_michael"
velocidade = 1.0
dispositivo = "{disp_voz}"
[traducao]
pasta_marian = "marian"
[filtros]
duracao_minima_s = 0.4
duracao_maxima_s = 20
limite_sem_fala = 0.6
[glossario]
arquivo = "glossario.toml"
"""


def escrever(tmp_path, modo=1, cable="CABLE Input", volume_fone=0.3, disp_voz="cuda"):
    p = tmp_path / "config.toml"
    p.write_text(
        CONFIG_MINIMA.format(modo=modo, cable=cable, volume_fone=volume_fone, disp_voz=disp_voz), encoding="utf-8"
    )
    return p


def test_dispositivo_da_voz_invalido(tmp_path):
    with pytest.raises(ErroConfig):
        carregar_config(escrever(tmp_path, disp_voz="tpu"))


def test_carrega_config_do_repo():
    c = carregar_config(RAIZ / "config.toml")
    assert c.tecla == "t" and c.modo == 1 and c.volume_fone == 0.3
    assert c.dispositivo_voz == "cuda"
    assert c.so_com_jogo_em_foco is True and c.processo_jogo == "ROB RUN.exe"
    assert c.cable == "CABLE Input"
    assert "%" not in str(c.arquivo_kokoro)
    assert c.arquivo_glossario == RAIZ / "glossario.toml"


def test_foco_tem_padrao_quando_falta_no_arquivo(tmp_path):
    c = carregar_config(escrever(tmp_path))
    assert c.so_com_jogo_em_foco is True and c.processo_jogo == "ROB RUN.exe"


def test_caminho_relativo_resolvido_pela_pasta_do_arquivo(tmp_path):
    c = carregar_config(escrever(tmp_path))
    assert c.pasta_marian == tmp_path / "marian"


def test_modo_invalido(tmp_path):
    with pytest.raises(ErroConfig):
        carregar_config(escrever(tmp_path, modo=2))


def test_volume_invalido(tmp_path):
    with pytest.raises(ErroConfig):
        carregar_config(escrever(tmp_path, volume_fone=1.5))


def test_cable_vazio_e_erro(tmp_path):
    with pytest.raises(ErroConfig):
        carregar_config(escrever(tmp_path, cable=""))
