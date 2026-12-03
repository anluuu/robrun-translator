import pytest

from tradutor.dispositivos import Dispositivo, DispositivoNaoEncontrado, resolver_dispositivo

DISP = [
    Dispositivo(1, "CABLE Input (VB-Audio Virtual Cable)", "MME", 0, 2, 44100),
    Dispositivo(7, "CABLE Input (VB-Audio Virtual Cable)", "Windows WASAPI", 0, 2, 48000),
    Dispositivo(3, "Microfone (fifine Microphone)", "Windows WASAPI", 1, 0, 48000),
]


def test_prefere_wasapi():
    assert resolver_dispositivo("cable input", "saida", DISP, None).indice == 7


def test_ignora_tipo_errado():
    with pytest.raises(DispositivoNaoEncontrado):
        resolver_dispositivo("fifine", "saida", DISP, None)


def test_dispositivo_ausente_lista_opcoes():
    with pytest.raises(DispositivoNaoEncontrado, match="CABLE Input"):
        resolver_dispositivo("headset xyz", "saida", DISP, None)


def test_vazio_usa_padrao():
    assert resolver_dispositivo("", "entrada", DISP, 3).indice == 3
