# Tradutor de voz PT→EN para o Rob Run

Você segura **T**, fala em português e solta. Cerca de meio segundo a um segundo depois, os outros jogadores ouvem a frase em inglês no chat de voz do jogo, e você ouve a mesma frase baixinho no seu fone. Tudo roda no seu PC.

## Como usar

1. Feche o que não precisa (Chrome, Discord, launchers). O tradutor usa ~1,3GB de RAM e ~2GB da placa de vídeo.
2. Dê dois cliques em **`iniciar.bat`**. Os modelos levam uns 10–30 segundos para carregar. Aparece uma janelinha escura, sempre por cima das outras.
3. No jogo, **segure T enquanto fala** em português e **solte** no fim da frase. O T só grava com o Rob Run em primeiro plano: digitando no Discord ou no navegador, nada acontece.

A janelinha mostra:
- **estado**: pronto / gravando / traduzindo / enviando / ignorado / erro
- **enviei:** a frase em inglês que foi para o jogo
- **entendi:** o que foi entendido em português (só no modo 3)
- **latência:** o tempo entre soltar o T e a voz começar
- **1 · direto / 3 · glossário**: troca o modo na hora

Para a janelinha aparecer por cima do jogo, deixe o Rob Run em **janela sem bordas**. Em tela cheia exclusiva ela fica escondida, mas o tradutor continua funcionando.

## Configuração do jogo (Bate-papo de voz)

| Opção | Valor |
|---|---|
| Modo do bate-papo de voz | **Sempre ligado** |
| Dispositivo de entrada | **CABLE Output (VB-Audio Virtual Cable)** |
| Volume do microfone | 1,00 |
| Cancelamento de eco / Supressão de ruído / Ganho automático | **desligados** |

No Windows, a **saída de som padrão** deve ser o seu fone (HyperX), **não** o CABLE Input. Se o CABLE estiver como padrão, o som do PC vai parar no chat de voz do jogo. O ajuste fica em Configurações → Sistema → Som → Saída.

## Os dois modos

- **1 · direto** (padrão): o Whisper ouve o português e já devolve o inglês. É o mais natural.
- **3 · glossário**: transcreve o português, troca as gírias do `glossario.toml` e traduz com um tradutor dedicado. Use quando uma gíria sair errada no modo 1.

## Personalizar

- **`glossario.toml`**: gírias e callouts, no formato `"como você fala" = "como sai em inglês"`. No modo 3 a troca é exata; no modo 1 serve como dica.
- **`config.toml`**: tecla, dispositivos, volumes (`fone = 0.3` é o volume no seu fone), voz (`am_michael`, ou vozes `af_*` femininas) e velocidade. Com `so_com_jogo_em_foco = false` o T grava em qualquer janela. Se o jogo mudar o nome do executável, ajuste `processo_jogo`.

Depois de editar qualquer um dos dois, feche e abra o tradutor de novo.

## Problemas comuns

- **O T não faz nada com o jogo em foco:** feche e abra o `iniciar.bat` com **Executar como administrador**. Se ainda assim não funcionar, confira no Gerenciador de Tarefas (aba Detalhes) o nome do executável do jogo e coloque em `processo_jogo`.
- **"Não achei o dispositivo…":** rode `iniciar.bat --listar-dispositivos` e copie um pedaço do nome certo para o `config.toml`.
- **"O fone está apontando para o mesmo dispositivo do CABLE":** coloque o nome do seu fone em `dispositivos.fone`.
- **Aparece "ignorado (fala curta demais)":** segure o T por mais de meio segundo.
- **"Não consegui carregar os modelos":** rode `scripts\baixar_modelos.ps1` com internet.
- **Mudei o fone/microfone de porta USB:** feche e abra o tradutor; ele só enxerga os dispositivos na hora em que abre.
- **O FPS caiu:** em `config.toml`, mude `[voz] dispositivo = "cpu"`. A voz fica ~0,4s mais lenta, mas libera ~0,9GB da placa de vídeo.

## Para desenvolvedores

- Instalação do zero (precisa de Python 3.12 e internet):
  1. `scripts\instalar.ps1`: cria o ambiente em `%USERPROFILE%\.tts-robrun\venv`.
  2. `scripts\baixar_modelos.ps1`: baixa a voz, o Whisper e o tradutor do modo 3 (~2GB).

  Os modelos ficam em `%USERPROFILE%\.tts-robrun\modelos` e `...\hf`, fora do OneDrive e fora do AppData (apps da Microsoft Store, como o Claude, enxergam o AppData de um jeito próprio). O `iniciar.bat` roda offline e não baixa nada sozinho.
- Testes: `pytest` (rápidos) e `pytest -m gpu` (precisam da GPU e dos modelos).
- Medir: `python scripts\benchmark.py --modo 1` (ou `--loop` para jogar com a carga ativa).
- Processar um arquivo: `iniciar.bat --wav arquivo.wav [--sem-audio]`.
- Design e plano: `docs/superpowers/`.
