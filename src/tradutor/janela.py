"""Janelinha sempre no topo com o estado e a legenda da última frase."""

import queue
import tkinter as tk
from typing import Callable

from tradutor.pipeline import Notificacao

CORES = {
    "pronto": "#5b6270",
    "gravando": "#d64545",
    "traduzindo": "#d99a1e",
    "falando": "#2e9e5b",
    "ignorado": "#6b7a99",
    "erro": "#8b1e1e",
}
TEXTOS = {
    "pronto": "pronto — segure T para falar",
    "gravando": "gravando…",
    "traduzindo": "traduzindo…",
    "falando": "enviando para o jogo",
    "ignorado": "ignorado",
    "erro": "erro",
}
MOTIVOS = {
    "curto": "fala curta demais",
    "vazio": "não entendi nada",
    "sem_fala": "não parecia fala",
    "alucinacao": "ruído descartado",
}
FUNDO, TEXTO, APAGADO = "#1d2026", "#e8eaed", "#9aa0aa"


class EstadoTela:
    """Qual estado mostrar: enquanto a tecla está apertada, 'gravando' ganha de tudo."""

    def __init__(self):
        self._gravando = False
        self._ultimo = "pronto"

    def gravando(self, ativo: bool) -> None:
        self._gravando = ativo

    def aplicar(self, n: Notificacao) -> None:
        self._ultimo = n.estado

    @property
    def rotulo(self) -> str:
        return "gravando" if self._gravando else self._ultimo


class Janela:
    def __init__(self, modo_inicial: int, ao_trocar_modo: Callable[[int], None], tecla: str = "t"):
        self._fila: queue.Queue[Notificacao | bool] = queue.Queue()
        self._ao_trocar_modo = ao_trocar_modo
        self._tecla = tecla.upper()
        self._tela = EstadoTela()
        self._detalhe: tuple[str, str] = ("pronto", "")

        r = self.raiz = tk.Tk()
        r.title("Tradutor PT→EN")
        r.attributes("-topmost", True)
        r.configure(bg=FUNDO)
        r.geometry("380x150")
        r.minsize(300, 130)
        fonte = ("Segoe UI", 10)

        self._estado = tk.Label(r, font=("Segoe UI", 11, "bold"), fg="white", anchor="w", padx=8, pady=4)
        self._estado.pack(fill="x")
        self._entendi = tk.Label(r, font=fonte, fg=APAGADO, bg=FUNDO, anchor="w", justify="left", padx=8)
        self._enviei = tk.Label(r, font=fonte, fg=TEXTO, bg=FUNDO, anchor="w", justify="left", padx=8)
        self._enviei.pack(fill="x", pady=(4, 0))

        rodape = tk.Frame(r, bg=FUNDO)
        rodape.pack(fill="x", side="bottom", pady=4)
        self._latencia = tk.Label(rodape, font=("Segoe UI", 9), fg=APAGADO, bg=FUNDO, padx=8)
        self._latencia.pack(side="left")
        self._modo = tk.IntVar(value=modo_inicial)
        for valor, rotulo in ((3, "3 · glossário"), (1, "1 · direto")):
            tk.Radiobutton(
                rodape, text=rotulo, variable=self._modo, value=valor, command=self._trocou_modo,
                font=("Segoe UI", 9), fg=TEXTO, bg=FUNDO, selectcolor="#33384a",
                activebackground=FUNDO, activeforeground=TEXTO, indicatoron=False, padx=6, relief="flat",
            ).pack(side="right", padx=2)

        r.bind("<Configure>", lambda e: self._ajustar_quebra())
        self._mostrar(Notificacao("pronto"))
        r.after(50, self._consumir)

    def _ajustar_quebra(self) -> None:
        largura = max(200, self.raiz.winfo_width() - 20)
        self._entendi.configure(wraplength=largura)
        self._enviei.configure(wraplength=largura)

    def _trocou_modo(self) -> None:
        self._ao_trocar_modo(self._modo.get())

    def notificar(self, n: Notificacao) -> None:
        """Pode ser chamado de qualquer thread."""
        self._fila.put(n)

    def marcar_gravando(self, ativo: bool) -> None:
        """Pode ser chamado de qualquer thread (ex.: o listener do teclado)."""
        self._fila.put(ativo)

    def _consumir(self) -> None:
        try:
            while True:
                item = self._fila.get_nowait()
                if isinstance(item, bool):
                    self._tela.gravando(item)
                    self._desenhar_estado()
                else:
                    self._mostrar(item)
        except queue.Empty:
            pass
        self.raiz.after(50, self._consumir)

    def _desenhar_estado(self) -> None:
        estado = self._tela.rotulo
        texto = TEXTOS[estado].replace("T ", f"{self._tecla} ")
        if estado == self._detalhe[0] and self._detalhe[1]:
            texto += self._detalhe[1]
        self._estado.configure(text=texto, bg=CORES[estado])

    def _mostrar(self, n: Notificacao) -> None:
        self._tela.aplicar(n)
        detalhe = ""
        if n.estado == "ignorado" and n.motivo:
            detalhe = f" ({MOTIVOS.get(n.motivo, n.motivo)})"
        if n.estado == "erro" and n.motivo:
            detalhe = f": {n.motivo[:80]}"
        self._detalhe = (n.estado, detalhe)
        self._desenhar_estado()

        if n.estado in ("falando", "ignorado"):
            if n.pt is not None:
                self._entendi.configure(text=f"entendi: {n.pt}")
                self._entendi.pack(fill="x", pady=(4, 0), before=self._enviei)
            else:
                self._entendi.pack_forget()
            self._enviei.configure(text=f"enviei: {n.en}" if n.estado == "falando" else f"(não enviado) {n.en or ''}")
        if n.latencia_ms is not None:
            self._latencia.configure(text=f"latência: {n.latencia_ms} ms")

    def rodar(self) -> None:
        self.raiz.mainloop()

    def fechar(self) -> None:
        self.raiz.destroy()
