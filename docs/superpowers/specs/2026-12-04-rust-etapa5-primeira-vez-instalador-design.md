# Etapa 5 — primeira vez, downloads e instalador

Data: 2026-12-04 · Status: rascunho para aprovação
Spec mãe: [2026-12-03-tradutor-rust-design.md](2026-12-03-tradutor-rust-design.md) (§7 Primeira vez, §8 Downloads, §10 Distribuição, §11 etapa 5)
Rascunho das telas: `.superpowers/brainstorm/onboarding.html` (aprovado com a spec mãe)

## 1. Intenção

As etapas 1–4 entregaram um programa completo, mas que só roda no PC do dono. Hoje a pasta de dados é
preenchida por um script (`scripts/rust-dev-setup.ps1`) que copia modelos e DLLs da instalação Python.
O PC de um amigo não tem nada disso.

Esta etapa torna o programa **instalável por um amigo, sozinho**: ele baixa um instalador pequeno
(Discord ou Drive), instala sem pedir administrador, e na primeira vez o próprio programa confere o PC,
baixa o resto, guia a configuração e termina com um teste que só toca no fone.

## 2. Metas, não-metas e anti-metas

**Metas**

- Instalador NSIS (gerado pelo Tauri) de uns 15–25 MB, instalado na pasta do usuário, sem UAC.
- As 5 telas da primeira vez (§5), na janela principal.
- Downloads de ~2,8 GB, só de fontes oficiais (§4), que:
  - começam na tela 1 e continuam em segundo plano;
  - retomam de onde pararam, inclusive depois de fechar o programa;
  - sobrevivem à internet caindo e voltando;
  - conferem o SHA-256 de cada arquivo;
  - depois de prontos, **o programa nunca mais acessa a internet**.
- "Refazer a configuração inicial" na ⚙.
- Arquivos faltando ou corrompidos depois da instalação: o programa percebe ao abrir e baixa de novo
  só o que falta.
- Testado num PC "limpo" (§8).

**Não-metas (agora)**

- Apagar a versão Python (`src/`, `iniciar.bat`, scripts Python). Fica para depois que um amigo
  confirmar que a versão nova funciona. Escolha do autor, aceita pelo dono.
- Atualização automática, assinatura digital, instalar o VB-Cable pelo programa (spec mãe §2).
- Página de download. O dono manda o instalador e um guia curto (§7).
- Suporte a placas AMD (fica para a análise do port, depois).

**Anti-metas**

- Qualquer som indo para o CABLE durante a primeira vez. O teste final, o "▶ Tocar teste" e o medidor
  do microfone nunca tocam no CABLE, mesmo que o jogo esteja aberto e em foco.
- Um amigo ficar preso sem saber o que fazer: toda falha (sem NVIDIA, driver velho, disco cheio,
  internet fora, arquivo corrompido, site fora do ar) diz o que fazer em uma frase.
- Baixar de qualquer lugar que não seja a fonte oficial de cada arquivo, ou sem conferir o SHA-256.
- O programa ficar mais lento ou o jogo perder FPS por causa das DLLs enxugadas (§4).
- Qualquer coisa que o EasyAntiCheat veja como interferência. Nada do que esta etapa faz toca no jogo.

## 3. Abordagens consideradas

**De onde vêm os arquivos grandes (escolha do dono: fontes oficiais)**

1. **Fontes oficiais, com versões e SHA-256 fixos no programa (escolhida).** Nada para hospedar. As
   DLLs da NVIDIA e da Microsoft vêm dos pacotes que elas mesmas publicam no PyPI, que são zips com
   hash publicado e exatamente as versões que já rodam no PC do dono.
2. **Zip próprio só com o necessário.** Menor e num lugar só, mas o projeto não tem repositório no
   GitHub nem hospedagem, e cada versão exigiria reenviar ~1,5 GB.
3. **Arquivos "redist" do site da NVIDIA.** Oficiais, mas o cuDNN sozinho tem 1,9 GB. Descartado.

**Onde ficam as telas da primeira vez (escolha do autor: na janela principal)**

1. **Na janela principal, no lugar do conteúdo normal (escolhida).** Mesma largura (~380 px), mesmo
   estilo, e o "refazer" da ⚙ reaproveita tudo.
2. **Uma janela separada de assistente.** Mais uma janela para manter e para esconder depois.

**Como baixar (escolha do autor: `ureq` numa thread)**

1. **`ureq` (HTTP simples, bloqueante) numa thread própria + `sha2` (escolhida).** Pouco código, fácil
   de testar, sem runtime assíncrono a mais. Precisa do OK do dono para instalar as duas bibliotecas.
2. **`reqwest` assíncrono.** O Tauri já traz tokio, mas reqwest puxa muito mais dependências para um
   downloader de um arquivo por vez.

**Instalador (decidido na spec mãe: NSIS do Tauri)**

- Precisa do Tauri CLI (`cargo install tauri-cli`) e do NSIS, que o próprio Tauri baixa ao gerar o
  instalador. Os dois só rodam na máquina do dono, ao gerar o instalador. Precisam do OK do dono.

## 4. O que é baixado

Versões fixas, as mesmas que já funcionam no PC do dono. O SHA-256 de cada arquivo fica no código
(lista fixa). O hash vem da própria fonte (o "ETag" do Hugging Face, os "digests" do PyPI) e é
conferido contra as cópias que já estão em `rust-data`.

| Arquivo | Fonte | Tamanho | O que se aproveita |
|---|---|---|---|
| `ggml-medium-q8_0.bin` | Hugging Face `ggerganov/whisper.cpp` | 823 MB | o arquivo → `models/whisper/` |
| `ggml-silero-v5.1.2.bin` | Hugging Face `ggml-org/whisper-vad` | 0,9 MB | o arquivo → `models/whisper/` |
| `kokoro-v1.0.onnx` | GitHub `thewh1teagle/kokoro-onnx`, release `model-files-v1.0` | 326 MB | o arquivo → `models/kokoro/` |
| `voices-v1.0.bin` | idem | 28 MB | o arquivo → `models/kokoro/` |
| `nvidia_cudnn_cu12-9.29.0.40` (wheel) | PyPI (NVIDIA) | 698 MB | `nvidia/cudnn/bin/*.dll` → `runtime/` |
| `nvidia_cublas_cu12-12.9.2.10` (wheel) | PyPI (NVIDIA) | 553 MB | `cublas64_12.dll`, `cublasLt64_12.dll` → `runtime/` |
| `nvidia_cufft_cu12-11.4.1.4` (wheel) | PyPI (NVIDIA) | 200 MB | `cufft64_11.dll` → `runtime/` |
| `onnxruntime_gpu-1.22.0-cp312` (wheel) | PyPI (Microsoft) | 215 MB | `onnxruntime.dll`, `onnxruntime_providers_cuda.dll`, `onnxruntime_providers_shared.dll` → `runtime/` |

**Total: ~2,8 GB baixados**, ~3,6 GB instalados. Durante a instalação o pico chega a ~5,2 GB, porque
os wheels ficam no disco até serem extraídos. Por isso a tela 1 exige **6 GB livres**.

- **O `vocab.json` da Kokoro vai embutido no programa** (é pequeno). Deixa de ser um arquivo na pasta de
  dados.
- **O `cufft64_11.dll` é obrigatório.** O provedor CUDA do ONNX Runtime depende dele (conferido com
  `dumpbin /dependents`).
- **Fica de fora o que a pasta do dono tem a mais**: curand, cufftw, nvblas, o provedor TensorRT,
  nvrtc e nvJitLink.
  - O nvrtc só é usado pelos "engines compilados na hora" do cuDNN, e o cuDNN funciona sem ele.
  - **Condição:** o benchmark do §9 da spec mãe, rodado com a pasta enxugada, não pode ficar mais
    lento. Se ficar, entra o wheel `nvidia_cuda_nvrtc_cu12-12.9.86` (76 MB).
- **O `cudart64_12.dll` vai no instalador**, ao lado do .exe, e não é baixado. O whisper.cpp precisa
  dele antes de o programa abrir (ver `app/src-tauri/build.rs`). Ele sai do CUDA Toolkit 12.9, que pode
  ser redistribuído pela EULA da NVIDIA. Como deixa de ser baixado, sai da lista de obrigatórios de
  `runtime.rs`.
- O espeak-ng (DLL + `espeak-ng-data`, 19 MB) também vai no instalador, com a licença GPL-3 e o
  endereço do código-fonte da versão usada.

**Como o download se comporta**

- Um arquivo por vez, primeiro os modelos e depois as DLLs. O progresso é um número só ("1,2 de 2,8 GB")
  e o arquivo atual.
- Baixa para `downloads/<nome>.part` na pasta de dados e **retoma com `Range`** do ponto onde parou, ao
  voltar a internet ou ao reabrir o programa.
- No fim, confere o SHA-256. Se não bater, apaga e baixa de novo uma vez. Se falhar de novo, mostra
  "O arquivo X veio corrompido. Tente de novo mais tarde." e um botão "Tentar de novo".
- Wheel conferido → extrai só os arquivos da tabela (o `zip` já é dependência) → apaga o wheel.
- Sem internet: "Sem internet, tentando de novo…". Tenta de novo sozinho a cada poucos segundos, sem
  limite. O download nunca é a única coisa na tela: o jogador segue configurando.
- Disco cheio no meio: para e diz quanto espaço falta.
- Site respondeu 404 ou algo inesperado: "Um dos sites de download mudou. Avise quem te mandou o
  programa." Esse é o risco das fontes oficiais, e a mensagem precisa ser clara.
- **Ao abrir o programa (toda vez):** confere só se cada arquivo final existe e tem o tamanho esperado,
  o que é rápido. Faltou algo: abre uma tela "Baixando arquivos que faltam" com o mesmo progresso e, ao
  terminar, segue normalmente. O SHA-256 completo só roda logo depois de baixar.

## 5. As 5 telas

Seguem o rascunho aprovado. Aparecem quando a configuração inicial não foi concluída. Depois, o
programa abre direto na janela normal.

1. **Seu PC aguenta?**
   - O programa lê a placa, o driver e a memória de vídeo pelo `nvml.dll`, que vem com o driver da
     NVIDIA, e o espaço livre no disco. É só leitura, sem biblioteca nova (`libloading` já existe).
   - **Sem NVIDIA (ou sem o `nvml.dll`):** mostra "Por enquanto o tradutor só funciona com placas
     NVIDIA. Suporte a AMD está nos planos." e um botão Fechar.
   - **Driver antes do 528:** mostra "Atualize o driver da NVIDIA (precisa do 528 ou mais novo)" e um
     botão que abre a página de drivers da NVIDIA.
   - **Placa anterior à série RTX 20 / GTX 16** (capacidade de computação < 7.5): não roda, porque o
     whisper.cpp é compilado para 7.5, 8.6, 8.9 e 12.0.
   - **Menos de 6 GB de VRAM:** só um aviso ("o jogo pode ficar mais pesado").
   - **Menos de 6 GB livres no disco:** não roda, e diz quanto liberar.
   - Tudo certo → o download começa, e o botão Continuar fica liberado.
2. **VB-Cable.**
   - Procura uma saída com "CABLE Input" no nome.
   - Se faltar, mostra o passo a passo do rascunho, o botão "Abrir site ↗" (abre a página da VB-Audio
     no navegador padrão) e o botão "Conferir de novo".
   - Achou → ✓ e Continuar.
3. **Microfone e fone.**
   - Listas com o padrão do Windows já escolhido. O fone não pode ser o CABLE: se o padrão do Windows
     for o CABLE, a lista começa sem fone escolhido.
   - O **medidor do microfone** mostra uma barra que se mexe enquanto ele fala. Só lê o microfone e
     não toca nada.
   - O **"▶ Tocar teste"** toca um bipe só no fone, no volume escolhido (30% por padrão).
   - Mostra "Saída para o jogo: CABLE Input … detectado".
   - Continuar grava os dispositivos no `settings.toml`, pelo mesmo caminho da ⚙ quando o motor já
     está rodando.
4. **Rob Run e Windows.**
   - Mostra as instruções do jogo: "Sempre ligado", entrada "CABLE Output", supressão de ruído e ganho
     automático desligados.
   - Avisa se a saída padrão do Windows é o CABLE, com o botão "Abrir configurações de som ↗"
     (`ms-settings:sound`).
   - Mostra as teclas atuais (falar, trocar perfil, chamar a janela), "dá para mudar depois na ⚙".
5. **Teste final.**
   - Espera o download terminar, com o progresso na tela, e então carrega o motor, com a mensagem
     "Carregando os modelos na placa…".
   - Segure T e fale: a frase em português e a tradução aparecem, e a voz em inglês toca **só no fone**,
     com a latência.
   - Durante esta tela, **o T funciona com a janela do app em foco**, e tudo o que ele gera vai pela
     rota `HeadsetOnly`, mesmo que o jogo esteja em foco. Nada vai para o CABLE.
   - Botões "Testar de novo" e "Tudo certo, começar!". O segundo marca a configuração como concluída e
     mostra a janela normal, com o motor já carregado (não recarrega).

**Navegação:** "← Voltar" em todas as telas menos na 1. O progresso do download aparece numa faixa
fina no rodapé das telas 2–5.

**Fechar no meio:** o download continua na próxima vez que o programa abrir, e as telas começam de
novo na 1. Os dispositivos já escolhidos ficam salvos.

**"Refazer a configuração inicial" (⚙):**
- Abre a tela 1 com o motor rodando.
- A checagem e o download passam rápido, porque está tudo no lugar.
- A tela 3 troca dispositivos ao vivo, como a ⚙ já faz.
- A tela 5 usa o motor que já está carregado.

## 6. Como a configuração concluída é lembrada

- Um campo novo `setup_done` no `settings.toml`.
- **Sem arquivo** (PC novo) → `false`, e aparecem as telas.
- **Arquivo antigo sem o campo** (a pasta de dev do dono) → `true`, e a primeira vez não aparece para
  quem já usa.
- **Ao abrir:** `setup_done == false`, ou faltou algum arquivo → não carrega o motor e mostra as telas
  (ou só a tela de arquivos faltando, se `setup_done` for `true`).

## 7. Instalador e distribuição

- **Tauri NSIS, modo "currentUser":** instala em `%LOCALAPPDATA%\Tradutor Rob Run` (ou o padrão do
  Tauri para esse modo), sem pedir administrador, com atalho no menu Iniciar e na área de trabalho.
- **Leva:** `rrt-app.exe`, a interface (já embutida no exe), `cudart64_12.dll` ao lado do exe,
  `espeak-ng.dll` + `espeak-ng-data` + a licença GPL-3, e o ícone.
- **O programa acha o espeak primeiro ao lado do exe** e depois na pasta de dados. Assim o `rust-data`
  de dev continua funcionando.
- **WebView2:** o padrão do Tauri (baixa o instalador da Microsoft se faltar; o Windows 11 já tem).
- **Reinstalar por cima** mantém a pasta de dados (modelos, perfis, sons, configurações).
- **Desinstalar** remove o programa. A pasta de dados (~3,6 GB) só é apagada se o jogador marcar
  "apagar também os modelos e configurações" no desinstalador. Escolha do autor.
- **O build de release** usa `CUDAARCHS="75;86;89;120"` (já previsto em `scripts/rust-env.ps1`) e um
  script que gera o instalador a partir de uma pasta de dev completa.
- **Guia para os amigos:** um texto curto em PT-BR (`docs/amigos/como-instalar.md`) que o dono manda
  junto com o instalador. Ele explica:
  - "O Windows protegeu o computador → Mais informações → Executar assim mesmo", com imagem tirada no
    teste do §8;
  - o que fazer se o antivírus reclamar;
  - que precisa de placa NVIDIA e do VB-Cable.

## 8. Teste no PC limpo

- **Antes, na máquina do dono:**
  - uma **conta nova do Windows**. O CUDA Toolkit não está no PATH do sistema (conferido), então
    a conta nova não tem `rust-data`, nem DLLs à mão, nem variáveis de dev;
  - ali: instalar, passar pelas 5 telas, baixar tudo e jogar uma partida.
  - Isso precisa do dono (criar a conta e entrar nela).
- **Sem NVIDIA:**
  - o .exe carrega o `cudart64_12.dll` ao abrir. Precisa ser confirmado que ele **abre e mostra a
    mensagem** num PC sem driver da NVIDIA, em vez de fechar sem aviso;
  - o amigo com a RX 6600 é o teste natural. Outra opção é o Windows Sandbox, mas ativá-lo muda uma
    configuração do Windows e precisa do OK do dono;
  - se não abrir, o plano B é o instalador checar o `nvcuda.dll` e recusar com a mesma mensagem.
- **Aceite final:** um amigo com NVIDIA instala sozinho, sem ajuda além do guia.

## 9. Restrições (valem as da spec mãe e as do projeto)

- Código, identificadores, comentários e commits em inglês; interface em PT-BR.
- Downloads e instalação de ferramentas (`ureq`, `sha2`, Tauri CLI, NSIS) só com o OK do dono no chat.
- Os testes nunca acessam a internet, nunca abrem o CABLE e nunca gravam em `%LOCALAPPDATA%`:
  - o downloader é testado contra um servidor HTTP local, dentro do teste;
  - o teste cobre `Range`, a queda no meio, o hash errado, o 404 e o disco cheio simulado.
- Nada de chamar APIs sobre a janela do jogo. Abrir links usa `ShellExecuteW` (só um recurso a mais do
  crate `windows`, que já é dependência).
- Não mexer no driver da NVIDIA.

## 10. Deixado para o builder

- A divisão em módulos (por exemplo, `crates/engine/src/setup/{gpu,manifest,download}.rs`) e os
  comandos e eventos do Tauri entre as telas e o backend.
- O SHA-256 exato de cada arquivo. Vem da fonte e é conferido contra as cópias em `rust-data`.
- O visual das telas, dentro do rascunho e do estilo atual.
- O intervalo de nova tentativa sem internet e o tamanho dos blocos do download.
- Como o instalador junta `cudart` e espeak: um script de release que copia de `rust-data` para uma
  pasta de recursos do bundle.
