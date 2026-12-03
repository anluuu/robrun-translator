"""Ponto de entrada: python -m tradutor [--config ...] [--listar-dispositivos] [--wav ARQ] [--sem-audio]"""

import argparse
import sys
import time
from pathlib import Path

RAIZ = Path(__file__).resolve().parents[2]


def _listar() -> None:
    from tradutor.dispositivos import listar_dispositivos

    print(f"{'#':>3}  {'API':<20}{'entradas':>9}{'saídas':>8}  nome")
    for d in listar_dispositivos():
        print(f"{d.indice:>3}  {d.api:<20}{d.entradas:>9}{d.saidas:>8}  {d.nome}")


def _resolver_dispositivos(cfg):
    from tradutor.dispositivos import (
        checar_fone_diferente_do_cable,
        listar_dispositivos,
        padroes_do_windows,
        resolver_dispositivo,
    )

    todos = listar_dispositivos()
    ent_padrao, sai_padrao = padroes_do_windows()
    entrada = resolver_dispositivo(cfg.entrada, "entrada", todos, ent_padrao)
    cable = resolver_dispositivo(cfg.cable, "saida", todos, None)
    fone = resolver_dispositivo(cfg.fone, "saida", todos, sai_padrao)
    checar_fone_diferente_do_cable(cable, fone)
    return entrada, cable, fone


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(prog="tradutor", description="Tradutor de voz PT→EN para o chat do jogo")
    ap.add_argument("--config", type=Path, default=RAIZ / "config.toml")
    ap.add_argument("--listar-dispositivos", action="store_true", help="mostra os dispositivos de áudio e sai")
    ap.add_argument("--wav", type=Path, help="processa um .wav em vez do microfone e sai")
    ap.add_argument("--sem-audio", action="store_true", help="com --wav: não toca nada")
    args = ap.parse_args(argv)

    if args.listar_dispositivos:
        _listar()
        return 0

    from tradutor.config import ErroConfig, carregar_config
    from tradutor.dispositivos import DispositivoNaoEncontrado

    try:
        cfg = carregar_config(args.config)
        dispositivos = None if (args.wav and args.sem_audio) else _resolver_dispositivos(cfg)
    except (ErroConfig, DispositivoNaoEncontrado) as e:
        print(f"\n[ERRO] {e}\n\nDica: rode  iniciar.bat --listar-dispositivos  para ver os nomes.")
        return 1

    from tradutor.cuda_dlls import preparar_cuda

    preparar_cuda()
    from tradutor.audio_saida import FilaReproducao, ReprodutorMudo, abrir_reprodutor
    from tradutor.glossario import carregar_glossario
    from tradutor.pipeline import Notificacao, Pipeline
    from tradutor.reconhecimento import Reconhecedor
    from tradutor.traducao import MotorMarian, TradutorDireto, TradutorMarian
    from tradutor.voz import Sintetizador

    print("Carregando modelos (uns 10–30 segundos)…")
    try:
        glossario = carregar_glossario(cfg.arquivo_glossario)
        rec1 = Reconhecedor(cfg.modelo_whisper, cfg.compute_type, cfg.beam_size)
        rec3 = rec1 if cfg.modelo_whisper_modo3 == cfg.modelo_whisper else Reconhecedor(
            cfg.modelo_whisper_modo3, cfg.compute_type, cfg.beam_size)
        tradutores = {1: TradutorDireto(rec1, glossario)}
        if (cfg.pasta_marian / "model.bin").exists():
            tradutores[3] = TradutorMarian(rec3, glossario, MotorMarian(cfg.pasta_marian))
        else:
            print(f"[aviso] Modo 3 indisponível: não achei o tradutor em {cfg.pasta_marian}")
        sint = Sintetizador(cfg.arquivo_kokoro, cfg.arquivo_vozes, cfg.voz, cfg.velocidade, cfg.dispositivo_voz)
        rec1.aquecer()
        if rec3 is not rec1:
            rec3.aquecer()
        sint.aquecer()
    except Exception as e:  # noqa: BLE001 - mensagem clara em vez de traceback
        print(f"\n[ERRO] Não consegui carregar os modelos: {e}\n\n"
              "Se é a primeira vez, rode  scripts\\baixar_modelos.ps1  (precisa de internet).")
        return 1

    # Avisos (ex.: fone falhou) vão para o console até a janela existir; depois, para a janela.
    destino_aviso = {"f": lambda txt: print(f"[aviso] {txt}")}

    def avisar(txt: str) -> None:
        destino_aviso["f"](txt)

    if dispositivos is None:
        reprodutor = ReprodutorMudo()
    else:
        _, cable, fone = dispositivos
        try:
            reprodutor = abrir_reprodutor(cable, fone, cfg.volume_cable, cfg.volume_fone, ao_aviso=avisar)
        except Exception as e:  # noqa: BLE001
            print(f"\n[ERRO] Não consegui abrir o CABLE ('{cable.nome}'): {e}")
            return 1

    if args.wav:
        import numpy as np
        import soundfile as sf

        from tradutor.audio_util import Audio

        dados, taxa = sf.read(args.wav, dtype="float32", always_2d=True)
        fila = FilaReproducao(reprodutor, ao_erro=lambda e: print(Notificacao("erro", motivo=str(e))))
        pipeline = Pipeline(tradutores, sint, fila, cfg, print)
        pipeline.processar(Audio(np.asarray(dados.mean(axis=1), np.float32), taxa), time.monotonic())
        pipeline.aguardar()
        pipeline.parar()
        fila.parar()
        reprodutor.fechar()
        return 0

    from tradutor.gravador import Gravador
    from tradutor.janela import Janela
    from tradutor.tecla import ControladorTecla

    entrada = dispositivos[0]
    pipeline = None

    def trocar_modo(modo: int) -> None:
        if modo not in tradutores:
            janela.notificar(Notificacao("erro", motivo="modo 3 indisponível (tradutor não instalado)"))
            return
        pipeline.modo = modo

    janela = Janela(cfg.modo if cfg.modo in tradutores else 1, trocar_modo, cfg.tecla)
    destino_aviso["f"] = lambda txt: janela.notificar(Notificacao("erro", motivo=txt))
    fila = FilaReproducao(reprodutor, ao_erro=lambda e: janela.notificar(Notificacao("erro", motivo=str(e))))
    pipeline = Pipeline(tradutores, sint, fila, cfg, janela.notificar)
    pipeline.modo = cfg.modo if cfg.modo in tradutores else 1
    gravador = Gravador(entrada, cfg.duracao_maxima_s)
    gravador.abrir()

    def apertou() -> None:
        gravador.iniciar()
        janela.marcar_gravando(True)

    def soltou(t: float) -> None:
        janela.marcar_gravando(False)
        # 200 ms de cauda: o fim da última palavra ainda está chegando do microfone.
        gravador.parar_depois(0.2, lambda audio: pipeline.processar(audio, t))

    if cfg.so_com_jogo_em_foco:
        from tradutor.foco import verificador_de_foco

        tecla = ControladorTecla(cfg.tecla, apertou, soltou, permitido=verificador_de_foco(cfg.processo_jogo))
    else:
        tecla = ControladorTecla(cfg.tecla, apertou, soltou)
    tecla.iniciar()
    print(f"Pronto. Microfone: {entrada.nome} · jogo: {dispositivos[1].nome} · fone: {dispositivos[2].nome}")
    try:
        janela.rodar()
    finally:
        tecla.parar()
        gravador.fechar()
        pipeline.parar()
        fila.parar()
        reprodutor.fechar()
    return 0


if __name__ == "__main__":
    sys.exit(main())
