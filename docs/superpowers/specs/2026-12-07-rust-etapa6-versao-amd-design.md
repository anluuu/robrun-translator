# Etapa 6 — versão AMD (segundo instalador)

Spec mãe: `2026-12-03-tradutor-rust-design.md`. Etapa anterior: `2026-12-04-rust-etapa5-primeira-vez-instalador-design.md`.
Base técnica: o spike de 2026-12-07 (`docs/superpowers/benchmarks/2026-12-07-spike-amd.md`, branch `spike/amd`).

## 1. Intenção

O tradutor existe para ser dado aos amigos que jogam Rob Run. Um deles, o que fez a própria versão usando APIs na nuvem,
tem uma **AMD RX 6600** e hoje não consegue rodar nada: o programa é só NVIDIA (CUDA). O dono quer que ele instale o
tradutor de verdade, do mesmo jeito que os amigos com NVIDIA: um instalador, as telas da primeira vez, os downloads e o
jogo.

O spike mostrou o caminho: o Whisper roda em **Vulkan** quase tão rápido quanto em CUDA, e o Kokoro roda em
**DirectML** depois de reescrever 3 operações do modelo, só que com a voz mais lenta (≈0,7–0,8 s até a voz, contra
≈0,5 s na NVIDIA, medido numa RTX 4060 com o jogo aberto). A RX 6600 em si ainda não foi medida: o amigo vai rodar o
pacote de teste (`releases/tag/teste-amd`).

## 2. Metas, não-metas e anti-metas

**Metas**

- Um segundo instalador, **"AMD"**, gerado do mesmo código que o NVIDIA, com as mesmas telas, perfis, efeitos,
  soundboard e janelinha.
- No PC AMD, a primeira vez baixa só o que a versão AMD usa, das fontes oficiais, com Range e SHA-256 como hoje.
- A tela "Seu PC aguenta?" funciona em qualquer placa (lê pelo DirectX, não pela biblioteca da NVIDIA) e aponta o
  instalador certo quando a placa é da outra marca.
- O amigo da RX 6600 instala, passa pelas 5 telas e joga uma partida com a voz saindo no jogo.

**Não-metas (agora)**

- Um instalador só que detecta a placa (§3).
- Prometer Intel. A versão AMD deve rodar em Intel Arc (Vulkan e DirectML são genéricos), mas ninguém vai testar.
- Modo só no processador como produto. O processador entra só como reserva do Kokoro (§5.2).
- Voz mais rápida na AMD (LSTMs do Kokoro no processador, Kokoro em Vulkan). Fica para depois, se os números do amigo
  pedirem.
- Meta de tempo para a versão AMD. As metas da spec mãe (§9: ≤500/550/900 ms) continuam valendo só para NVIDIA; na AMD
  os números são medidos e registrados, não cobrados (§9 deste documento).

**Anti-metas (seria um fracasso mesmo funcionando)**

- A versão NVIDIA mudar de comportamento ou ficar mais lenta. O build NVIDIA tem que sair idêntico ao de hoje no que
  roda (mesmas bibliotecas, mesmos números de benchmark).
- Um instalador AMD que falha calado: placa sem Vulkan, DirectML que não carrega ou modelo errado precisam virar uma
  frase clara na tela, nunca um programa que abre e não fala.
- Baixar de lugar não oficial. A única exceção é o Kokoro reescrito, que só existe na Release do próprio repositório
  (§4).

## 3. Abordagens consideradas

1. **Dois instaladores do mesmo código (escolhida pelo dono).** Uma *feature* de compilação escolhe NVIDIA (CUDA) ou
   AMD (Vulkan + DirectML). A versão NVIDIA não muda; cada instalador leva e baixa só o que usa. Custo: o amigo tem que
   pegar o instalador certo, então cada um avisa quando a placa é da outra marca.
2. **Um instalador que detecta a placa.** Mais simples para quem instala, mas o programa teria que levar CUDA e Vulkan
   juntos, e essa mistura só dá para validar no PC do amigo; um erro quebraria também quem tem NVIDIA. Descartada.
3. **Kokoro no processador na AMD.** Funciona sem reescrever o modelo, mas no spike foi tão lento quanto o DirectML
   e depende do processador do amigo. Fica como reserva automática (§5.2), não como caminho principal.

## 4. O que a versão AMD baixa

Mesmos mecanismos da etapa 5 (`setup::manifest`, `installed.toml`, Range, SHA-256). A lista AMD:

| id | o quê | fonte | tamanho |
|---|---|---|---|
| whisper | `ggml-medium-q8_0.bin` | Hugging Face (o mesmo de hoje) | 823 MB |
| vad | `ggml-silero-v5.1.2.bin` | Hugging Face (o mesmo) | 0,9 MB |
| kokoro-dml | `kokoro-v1.0-dml.onnx` (Kokoro com as 3 operações reescritas) | Release `modelos-amd-v1` deste repositório | ≈325 MB |
| voices | `voices-v1.0.bin` | GitHub kokoro-onnx (o mesmo) | 28 MB |
| onnxruntime-dml | `onnxruntime.dll`, `DirectML.dll`, `onnxruntime_providers_shared.dll` | PyPI `onnxruntime-directml` 1.24.4 | 25 MB |

Total ≈1,2 GB (a NVIDIA baixa ≈2,8 GB). Nada de cuDNN, cuBLAS, cuFFT nem `cudart`.

- **O Kokoro reescrito** é gerado por `scripts/patch-kokoro-dml.py` (o script do spike, vindo para a main) a partir do
  `kokoro-v1.0.onnx` oficial, e publicado uma vez numa Release `modelos-amd-v1` (licença Apache-2.0, aviso em
  `THIRD-PARTY.txt`). A troca é exata: a saída no processador é igual bit a bit à do original (verificado no spike);
  o build registra o SHA-256 do arquivo publicado. No disco ele fica como `models/kokoro/kokoro-v1.0-dml.onnx`, ao
  lado do original, e o caminho do modelo (`DataDir::kokoro_model`) depende da versão: trocar de versão não apaga nem
  baixa de novo o modelo da outra.
- **ids diferentes** (`kokoro-dml`, `onnxruntime-dml`): quem trocar de versão no mesmo PC tem o `installed.toml`
  apontando o que falta, e os arquivos com o mesmo nome (`onnxruntime.dll`) são baixados de novo pela checagem de
  tamanho. A pasta de dados é a mesma (`%LOCALAPPDATA%\RobRunTranslator`); sobras da outra versão (cuDNN etc.) ficam
  até a desinstalação apagar os dados. *Decisão minha: simples, e trocar de versão é raro.*

## 5. O que muda no programa

### 5.1 Uma feature de compilação

- `rrt-engine` ganha as features `nvidia` (padrão) e `amd`, mutuamente exclusivas (erro de compilação se as duas ou
  nenhuma). `nvidia` = `whisper-rs/cuda` + `ort/cuda`; `amd` = `whisper-rs/vulkan` + `ort/directml`. O `rrt-app`
  repassa a feature.
- O que depende dela: o provedor do Kokoro (`tts.rs`), a lista do `runtime::prepare_runtime` (AMD só exige
  `onnxruntime.dll`), `manifest::items()`, a checagem do PC (§6) e os `build.rs` (o `/DELAYLOAD` do cuBLAS e o
  `cudart` ao lado do exe são só NVIDIA).
- No build NVIDIA nada muda de comportamento (anti-meta).

### 5.2 Kokoro na AMD: DirectML, com o processador de reserva

- Sessão DirectML com `memory_pattern` desligado e execução sequencial (exigência do DirectML).
- Se a sessão DirectML não abrir ou o aquecimento falhar, o Kokoro abre no processador e a janela mostra um aviso
  ("A voz está rodando no processador: pode sair mais devagar."). O programa nunca fica mudo por causa disso.
- Se os números do amigo mostrarem o processador mais rápido que o DirectML na RX 6600, o padrão vira processador.
  *A escolha do padrão fica para quando o `resultado.txt` chegar; o código aceita os dois.*

### 5.3 Whisper em Vulkan

- `whisper-rs` com a feature `vulkan` (whisper.cpp usa o primeiro dispositivo Vulkan). O VAD continua no processador,
  como hoje.
- Na primeira vez o Vulkan compila seus shaders (no spike: ≈20 s de carga, depois ≈4–6 s); a tela de carregamento
  precisa aguentar isso sem parecer travada.
- PCs com duas placas (vídeo integrado + placa dedicada): o Whisper e o DirectML têm que usar a mesma placa, a dedicada
  com mais memória. *Risco conhecido; como escolher fica com o builder (§10).*

## 6. A tela "Seu PC aguenta?" nas duas versões

A leitura da placa passa a ser pelo **DXGI** (DirectX, presente em todo Windows 10/11) nas duas versões: nome, memória
dedicada e fabricante (NVIDIA `0x10DE`, AMD `0x1002`, Intel `0x8086`), ignorando o adaptador de software da
Microsoft. A NVIDIA continua lendo driver e *compute capability* pelo `nvml` como hoje; a AMD não tem esse passo.

| versão | placa encontrada | resultado |
|---|---|---|
| NVIDIA | NVIDIA | igual a hoje |
| NVIDIA | só AMD/Intel | bloqueia: "Sua placa é {nome}. Use o instalador AMD do tradutor." + link da página de Releases |
| AMD | AMD | ok (memória < 6 GB: aviso, como hoje); sem `vulkan-1.dll` no sistema: bloqueia com "atualize o driver da placa" + link do driver AMD |
| AMD | NVIDIA | aviso, não bloqueio: "Sua placa é NVIDIA: o instalador NVIDIA deixa a voz mais rápida." + link da página de Releases |
| AMD | só Intel | aviso: "Placas Intel não foram testadas." |

Os links novos (página de Releases do repositório, drivers AMD) entram na lista fixa de `setup::links`. Espaço livre:
igual a hoje, com o `required_free` da lista AMD.

## 7. Instalador e distribuição

- `scripts/build-installer.ps1 -Gpu amd` gera o instalador AMD: feature `amd`, Vulkan SDK (`VULKAN_SDK`), e uma pasta de
  build **curta** (o gerador de shaders do Vulkan passa de 260 caracteres em `.tts-robrun\target-*`). Sem `-Gpu`, o
  NVIDIA de hoje, sem mudança.
- Arquivo de configuração próprio (`tauri.installer.amd.conf.json`): sem `cudart`, com espeak e licenças.
- Mesmo `productName` e `identifier`: instalar uma versão por cima da outra troca o programa (um tradutor por PC). Os
  arquivos de saída ganham a marca: `Tradutor Rob Run_0.2.0_x64-NVIDIA-setup.exe` e `..._x64-AMD-setup.exe`.
- Release **v0.2.0** com os dois instaladores e a correção do soundboard; notas dizendo qual baixar.
  `docs/amigos/como-instalar.md` e o README passam a explicar a escolha; a spec mãe troca a não-meta "Placas AMD/Intel"
  por "Intel (não testada)".

## 8. Testes

- Os testes do motor e do app passam nas duas versões: `scripts/test-engine.ps1` ganha `-Amd` (compila com a feature
  `amd`, Vulkan SDK e pasta curta). Testes puros novos: a tabela do §6 a partir de adaptadores DXGI montados à mão; a
  lista AMD do manifest (ids, tamanhos, SHA, `required_free`); a escolha de reserva do Kokoro (§5.2) a partir de um
  resultado de abertura simulado.
- O Kokoro reescrito tem um teste (ignorado sem os modelos, como os outros de GPU) que compara a saída dele com a do
  original no processador: diferença máxima 0.
- Benchmark NVIDIA depois da etapa: igual ao de antes (mesma máquina, mesmas condições). Benchmark AMD na 4060 com o
  build `amd` registrado ao lado.

## 9. Aceite

1. O build NVIDIA passa nos testes e no benchmark como antes, e o instalador NVIDIA continua funcionando na sua máquina.
2. O amigo da RX 6600 instala o `AMD-setup.exe`, passa pelas 5 telas (download, VB-Cable, mic e fone, teste) e joga uma
   partida em que o time ouve a voz em inglês. Os números dele (a frase de teste da tela 5 e o `resultado.txt` do
   pacote) vão para o documento de benchmark.
3. Na sua 4060, o instalador AMD avisa "sua placa é NVIDIA", mas funciona (prova de que a versão não depende de CUDA).

## 10. Restrições (valem as da spec mãe e as do projeto)

- Anti-cheat: nenhuma mudança; nada no jogo, teclas só lidas, links só da lista fixa.
- Áudio: nada toca no CABLE durante a configuração; testes não abrem o CABLE.
- Downloads, instalações (Vulkan SDK já instalado), abrir o app e trabalho pesado na GPU só com OK do dono no chat.
- Publicar no GitHub (a Release `modelos-amd-v1`, a v0.2.0, push) também só com OK do dono: é público.
- Código, comentários e commits em inglês; interface e documentos para amigos em PT-BR.

## 11. Deixado para o builder

- Nomes exatos das features e como o `compile_error!` garante uma só.
- Como ler o DXGI (crate `windows`, `IDXGIFactory1::EnumAdapters1`) e como testar a decisão sem placa.
- Como fazer o Whisper (Vulkan) e o DirectML usarem a mesma placa num PC com duas.
- O texto exato das frases novas e do aviso do Kokoro no processador.
- Se o patch do Kokoro roda num script Python do repositório (com `onnx`) ou noutro lugar; o que importa é ser
  reproduzível e o SHA-256 bater.
