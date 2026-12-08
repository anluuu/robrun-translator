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

## Versão Rust (em desenvolvimento)

Um `.exe` só, para compartilhar com os amigos, em dois instaladores do mesmo código: **NVIDIA** (Whisper e Kokoro em CUDA) e **AMD** (Whisper em Vulkan, Kokoro em DirectML, com reserva no processador se o DirectML falhar; a voz sai um pouco mais lenta). Placas Intel devem rodar com o instalador AMD, mas não foram testadas. A primeira tela do app confere a placa e aponta o instalador certo. Para rodar aqui:

1. Uma vez: `. .\scripts\rust-env.ps1` e depois `.\scripts\rust-dev-setup.ps1`. Copia modelos e DLLs da instalação Python para `%USERPROFILE%\.tts-robrun\rust-data` (~3,8GB).
2. Compilar: `. .\scripts\rust-env.ps1; cargo build -p rrt-app --release` (a primeira vez demora; o CUDA Toolkit 12.9, o CMake e o LLVM precisam estar instalados).
3. Abrir: `iniciar-rust.bat`. A janelinha mostra "carregando modelos…" e depois "pronto"; segure T no Rob Run.
4. Configurações: botão **⚙** no topo da janela. Dispositivos (microfone, saída para o jogo, fone ou "nenhum", volumes, ouvir minha voz ao vivo no fone), teclas (falar, trocar perfil, chamar esta janela), jogo (teclas só com o jogo em foco, nome do executável), glossário e valores avançados. Cada mudança vale na hora e é salva sozinha em `rust-data\settings.toml` (o app passa a escrever esse arquivo: comentários escritos à mão nele se perdem). Trocar um dispositivo reabre só o áudio, sem recarregar os modelos; com o T apertado a troca é recusada, e se o dispositivo novo não abrir o app continua com o anterior e avisa. Se o app nem chega a abrir por causa de um dispositivo, edite `settings.toml` (`mic`, `cable`, `headset`: um pedaço do nome; vazio = padrão do Windows); a janela mostra o erro e a lista de nomes disponíveis.
   - O topo da janela diz se o Rob Run está em foco (as teclas só funcionam com ele em foco, a não ser que essa opção esteja desligada).
   - **F7 no jogo** chama esta janela por cima do jogo, já com o foco; **Esc** ou F7 de novo devolvem o jogo. Aberta assim, ela só fica por cima até você clicar no jogo. A tecla pode ser trocada no ⚙.
   - **Janelinha de status:** com o jogo em foco, uma pílula no canto superior direito mostra "gravando…", a frase enviada, um aviso ou o perfil novo, e some sozinha. Ela nunca pega o foco nem os cliques. Só aparece com o Rob Run em **janela sem bordas** (em tela cheia exclusiva fica escondida).
5. Perfis de voz: clique num perfil na janela ou aperte **F6** no jogo para passar ao próximo. Em "✎ ajustar efeitos" dá para trocar a voz, a velocidade, o tom e os efeitos (robô, rádio, eco, megafone). "▶ Ouvir" e "🎤 Testar com minha voz" (segure o botão e fale) tocam **só no fone**. Os perfis ficam em `rust-data\profiles.toml`.
6. Tradução ligada/desligada: clique no cartão "Tradução PT→EN". Desligada, segurar T manda **a sua própria voz** ao vivo para o jogo, com o tom e os efeitos do perfil. O app sempre abre com a tradução ligada.
7. Soundboard: arraste um `.mp3`, `.wav` ou `.ogg` para a janela (até 9 sons, cortados em 30 s, volume igualado). Logo depois a janela pede a tecla do som: aperte uma letra, um número, F1–F12 ou uma tecla do teclado numérico (Esc deixa sem tecla, Del tira a tecla). Para trocar depois, clique na tecla do som; a tecla de **Parar** (padrão Num0) troca do mesmo jeito. No jogo, a tecla do som toca para o time e no seu fone. A tecla também chega ao jogo (o app só lê o teclado), então escolha uma que você não usa lá. Clicar num som na janela toca só no fone. A lista fica em `rust-data\sounds.toml` e as cópias dos arquivos em `rust-data\sounds\`.

Testes: `.\scripts\test-engine.ps1` (rápidos) e `.\scripts\test-engine.ps1 -Gpu` (também GPU e fone; nunca abrem o CABLE). Medir: `cargo run -p rrt-engine --release --bin benchmark`.

Versão AMD aqui (precisa do Vulkan SDK em `C:\VulkanSDK\1.4.363.1`): `. .\scripts\rust-env.ps1 -Amd` aponta o build para `%USERPROFILE%\rvk` (caminho curto: o build dos shaders Vulkan falha com caminhos longos) e os dados para `%USERPROFILE%\.tts-robrun\amd-data`; passe `$env:RRT_CARGO_FLAGS` ao cargo (`--no-default-features --features amd`). Testes: `.\scripts\test-engine.ps1 -Amd`. O Kokoro da versão AMD é o original com 3 operações reescritas para o DirectML (`scripts\patch-kokoro-dml.py`; `scripts\compare-kokoro.py` confere que a saída é a mesma).

### Instalador para os amigos

- Gerar: `powershell -NoProfile -ExecutionPolicy Bypass -File scripts\build-installer.ps1 [-Gpu amd]`.
  - NVIDIA (padrão): compila para todas as placas suportadas (RTX 20/GTX 16 até RTX 50) em `%USERPROFILE%\.tts-robrun\target-dist`, junta `cudart64_12.dll`, o espeak e as licenças (de `rust-data` e `app\src-tauri\licenses`) e cria `target-dist\release\bundle\nsis\Tradutor Rob Run_0.2.0_x64-NVIDIA-setup.exe`.
  - `-Gpu amd`: compila em `%USERPROFILE%\rvk-dist`, sem nenhum arquivo CUDA, e cria `rvk-dist\release\bundle\nsis\Tradutor Rob Run_0.2.0_x64-AMD-setup.exe`.
  - A primeira vez demora; precisa do Tauri CLI (`cargo install tauri-cli --version "^2" --locked`).
- O instalador põe o programa em `%LOCALAPPDATA%\Tradutor Rob Run`, sem pedir administrador. Na primeira vez que abre, o app mostra 5 telas (PC, VB-Cable, microfone e fone, configuração do jogo, teste) e baixa ~2,8 GB (NVIDIA) ou ~1,2 GB (AMD; o Kokoro reescrito vem da Release `modelos-amd-v1` deste repositório) das fontes oficiais para `%LOCALAPPDATA%\RobRunTranslator`, retomando de onde parou se a internet cair ou o app fechar. A ⚙ tem "Refazer a configuração inicial".
- Testar a primeira vez sem mexer nos seus dados: aponte `RRT_DATA_DIR` para uma pasta vazia antes de abrir o app.
- Conferir se os links de download dos dois instaladores continuam no ar (só o tamanho, sem baixar nada): `$env:RRT_ONLINE = "1"; cargo test -p rrt-engine manifest_sources_answer`.
- Guia para quem vai instalar: [docs/amigos/como-instalar.md](docs/amigos/como-instalar.md).
