"""Lê a tecla de falar (só leitura: nunca envia teclas para o jogo)."""

import time
from typing import Callable


def _nome_da_tecla(key) -> str:
    vk = getattr(key, "vk", None)
    if vk is not None and 0x41 <= vk <= 0x5A:  # A-Z: independe de Shift/Caps/Ctrl
        return chr(vk).lower()
    char = getattr(key, "char", None)
    if char:
        return char.lower()
    nome = getattr(key, "name", None)
    return nome.lower() if nome else ""


class ControladorTecla:
    def __init__(
        self,
        tecla: str,
        ao_apertar: Callable[[], None],
        ao_soltar: Callable[[float], None],
        relogio: Callable[[], float] = time.monotonic,
        permitido: Callable[[], bool] = lambda: True,
    ):
        self._tecla = tecla.lower()
        self._ao_apertar = ao_apertar
        self._ao_soltar = ao_soltar
        self._relogio = relogio
        self._permitido = permitido
        self._segurando = False
        self._bloqueado = False  # apertou fora do jogo: ignora até soltar
        self._listener = None

    def evento_apertou(self, nome: str) -> None:
        if nome.lower() != self._tecla or self._segurando or self._bloqueado:
            return  # outra tecla, ou auto-repeat do Windows
        if not self._permitido():
            self._bloqueado = True
            return
        self._segurando = True
        self._ao_apertar()

    def evento_soltou(self, nome: str) -> None:
        if nome.lower() != self._tecla:
            return
        if self._bloqueado:
            self._bloqueado = False
            return
        if not self._segurando:
            return
        self._segurando = False
        self._ao_soltar(self._relogio())

    def iniciar(self) -> None:
        from pynput import keyboard

        self._listener = keyboard.Listener(
            on_press=lambda k: self.evento_apertou(_nome_da_tecla(k)),
            on_release=lambda k: self.evento_soltou(_nome_da_tecla(k)),
            suppress=False,
        )
        self._listener.start()

    def parar(self) -> None:
        if self._listener is not None:
            self._listener.stop()
            self._listener = None
