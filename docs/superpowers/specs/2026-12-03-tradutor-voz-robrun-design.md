# Tradutor de voz PT→EN para o Rob Run — Design

Data: 2026-12-03 · Status: rascunho para aprovação

## Intenção e porquê

O usuário joga **Rob Run** (Unity, Steam) em servidor americano. O jogo tem chat de voz, mas o inglês dele não é fluente. Ele quer **falar em português e os outros jogadores ouvirem em inglês**, saindo pelo chat de voz do jogo como se fosse o microfone dele. Tudo roda **localmente no PC**, com baixa latência, durante a partida.

Por enquanto é **só o caminho de ida** (ele → gringos). Entender o que os outros falam fica para depois.

## Fluxo do usuário (decidido com ele)

1. Ele **segura T** e fala em português no microfone físico (Fifine USB).
2. **Solta T**. O programa traduz para inglês e sintetiza a voz em inglês.
3. A voz em inglês toca no **CABLE Input (VB-Audio Virtual Cable)**. O jogo está configurado para usar o **CABLE Output** como microfone, em modo **"Sempre ligado"**, então transmite a frase.
4. A mesma voz em inglês toca **baixinho no fone** do usuário, para ele saber o que foi enviado.
5. Uma **janelinha** mostra o que foi entendido e o que foi enviado ("entendi: … / enviei: …").

Os gringos só ouvem silêncio ou a frase em inglês. A voz original em português **nunca** chega ao jogo.

## Metas

- Latência de **~1–1,5s** entre soltar T e o início do som no CABLE. A janelinha mostra o tempo medido de cada frase.
- Não prejudicar o jogo: no modo 1, uso de VRAM em torno de **≤2,5GB** e processo com **≤~1,5GB de RAM**.
- Tradução de **callouts de jogo** que soem naturais, com uma **lista de gírias/termos editável** pelo usuário.
- Alternar entre os **dois modos de tradução** (abaixo) com uma chave na janelinha, para comparar em partida real.

## Não-metas (por agora)

- Traduzir a voz dos outros jogadores (EN→PT), seja com legenda ou com áudio.
- Clonar a voz do usuário.
- Detectar fala automaticamente sem tecla.
- Versão em Rust ou `.exe` empacotado.
- Serviços em nuvem.

## Anti-metas (falhas mesmo que "funcione")

- **Qualquer coisa que arrisque ban pelo EasyAntiCheat.** É proibido injetar código no jogo, ler a memória dele ou **simular teclas/inputs para o jogo**. O programa só lê o teclado globalmente e toca áudio num dispositivo do Windows.
- A voz em português vazar para o chat do jogo.
- O jogo travar ou perder FPS de forma perceptível por causa do tradutor.
- Mandar lixo para os gringos. Exemplos: alucinações do modelo em gravações vazias ("Thank you for watching"), ou frases cortadas por um toque acidental no T.

## Restrições (PC do usuário, medido em 2026-12-03)

- Windows 11 Pro, AMD Ryzen 7 5700X (8C/16T), **RTX 4060 8GB**, **16GB de RAM**.
- Com o Rob Run aberto e os apps desnecessários fechados: **~4GB de VRAM livre** e **~5GB de RAM livre**. O jogo usa ~2,7GB de RAM. Ele costuma ter TeamSpeak aberto (~900MB).
- **Python não está instalado**: o `python` do PATH é só o atalho da Microsoft Store. Precisa instalar um Python 3.12 de verdade.
- **VB-Audio Virtual Cable já está instalado** e selecionado no jogo.
- Configuração de voz do jogo: modo **Sempre ligado**, entrada **CABLE Output**, volume do microfone 1,00, **cancelamento de eco / supressão de ruído / ganho automático desligados** (precisam continuar desligados, porque a supressão de ruído pode cortar a voz sintética).
- O voice chat do jogo é o Epic Online Services RTC. Com o modo "Sempre ligado", o T fica livre: o jogo não o usa para nada de voz.
- Driver NVIDIA 621.14 (CUDA UMD 13.5), sem CUDA Toolkit instalado.
- A pasta do projeto não é repositório git: `C:\Users\luanc\OneDrive\Documents\tts-robrun`.

## Abordagens consideradas

| # | Como funciona | Prós | Contras |
|---|---|---|---|
| **1** | Whisper com `task=translate`: escuta PT e devolve EN direto. Depois vem o TTS. | Mais rápida (~1–1,2s), ~2GB de VRAM, menos peças | Tradução "certinha", não com cara de gamer; controle fraco sobre gírias |
| 2 | Whisper transcreve PT → LLM local pequeno traduz com glossário/estilo → TTS | Tradução mais natural, gírias certas | +0,5s, usa os ~4GB de VRAM restantes; risco real de queda de FPS |
| **3** | Whisper transcreve PT → glossário aplicado no texto PT → tradutor dedicado PT→EN (Opus-MT/Marian) na CPU → TTS | Leve, sem VRAM extra; termos do glossário saem certos | Fala casual fora do glossário pode soar mais robótica |
| — | Nuvem (Google/OpenAI etc.) | Sem GPU | Descartada: não é local, depende de internet, tem custo |

**Escolha do usuário:** começar pela **1** e incluir a **3** como modo alternativo, com uma chave na janelinha. A etapa de tradução precisa ser **trocável**, para a 2 poder entrar no futuro sem refazer o resto.

**Linguagem:** Python (decidido com o usuário). Rust foi considerado: daria um `.exe` único e menos RAM, mas não ganha latência, porque o gargalo é a inferência. Também tem ecossistema imaturo para Kokoro e Marian. Fica para depois, se ele quiser.

## Decisões de como fazer

Decididas com o usuário:
- Python; modo 1 como padrão e modo 3 alternável; segurar T para falar; saída no CABLE Input mais retorno baixo no fone; janelinha com legenda; lista de gírias editável; voz em inglês pronta (sem clonagem).

Escolhas minhas (técnicas), que o usuário pode contestar:
- **Sem PyTorch.** Para manter RAM e instalação leves:
  - Reconhecimento: **faster-whisper (CTranslate2)** na GPU, modelo **large-v3** em `int8_float16`, `language="pt"`. Modo 1 usa `task="translate"`; modo 3 usa `task="transcribe"` com o mesmo modelo carregado, para não ocupar VRAM em dobro.
  - Tradução do modo 3: **Opus-MT (Marian) PT→EN convertido para CTranslate2**, rodando na **CPU** em int8. O modelo exato fica a cargo do construtor.
  - Voz: **Kokoro via `kokoro-onnx`** na **CPU**, para não disputar a GPU com o jogo. Voz padrão masculina em inglês americano. Voz e velocidade ficam configuráveis.
- **Prioridade quando os limites apertarem (decidida pelo usuário):** 1º o jogo não pode travar nem perder FPS; 2º velocidade (≤1,5s); 3º qualidade do reconhecimento/tradução. **O primeiro passo da construção é um benchmark com o Rob Run aberto**: medir a latência e a VRAM do large-v3 `int8_float16` em frases curtas e longas, nos modos 1 e 3. Se não couber, cair para um modelo menor e manter a velocidade:
  - Modo 1: `medium` (o `large-v3-turbo` não serve para o modo 1, porque foi treinado sem a tarefa de tradução).
  - Modo 3: `large-v3-turbo` para transcrever.
  - Antes de trocar de modelo, tentar ajustes baratos: `beam_size=1`, VAD e TTS frase a frase.
- **Os modelos são carregados e "aquecidos" na inicialização**, para a primeira frase não demorar.
- **Glossário** em arquivo editável (TOML), com pares `termo PT → termo EN`:
  - Modo 3: substituição no texto em português antes da tradução, protegendo o termo para o tradutor não mexer nele.
  - Modo 1: como o Whisper traduz direto, os termos em inglês do glossário entram como dica (`initial_prompt`). É uma ajuda parcial, e isso foi aceito.
  - Vem com uma lista inicial de callouts comuns em PT-BR (ex.: "tá low" → "he's one shot", "rusha" → "push", "flanqueia" → "flank").
- **Proteção contra lixo:** gravações curtas demais (< ~0,4s) são ignoradas. Usar o VAD do faster-whisper e descartar resultados com `no_speech_prob` alto ou texto vazio. Nada é enviado ao jogo nesses casos; a janelinha mostra "ignorado".
- **Fila:** se ele falar uma nova frase enquanto a anterior ainda toca, a nova entra na fila e toca em seguida (sem cortar a anterior).
- **Saída de áudio:** a mesma frase toca em dois dispositivos ao mesmo tempo, CABLE Input com volume cheio e fone com volume configurável (padrão ~30%). Reamostrar para a taxa de cada dispositivo.
- **Leitura da tecla:** hook global só de leitura do teclado. O programa **não** envia teclas a ninguém. A tecla é configurável (padrão T).
- **Janelinha:** pequena, sempre no topo. Mostra estado (pronto / gravando / traduzindo / falando), "entendi / enviei", latência da última frase e a chave de modo 1 ↔ 3. **No modo 1 só existe "enviei"** (o texto em inglês): o Whisper traduz direto e não gera texto em português, e uma segunda passada de transcrição dobraria o trabalho da GPU durante o jogo. No modo 3 aparecem as duas linhas. Só aparece sobre o jogo se ele estiver em **janela sem bordas**; em tela cheia exclusiva ela fica escondida. Isso precisa constar nas instruções de uso.
- **Configuração** em `config.toml`: dispositivos de entrada e saída (por nome), tecla, modo, voz, velocidade, volumes e caminho do glossário. Na primeira execução, listar os dispositivos para facilitar.
- **Instalação:** Python 3.12 oficial, `venv` dentro da pasta do projeto, bibliotecas CUDA 12/cuDNN 9 via pip (pacotes `nvidia-*`) para o CTranslate2, sem precisar do CUDA Toolkit. Um script `.bat` para iniciar.

## A cargo do construtor

- Estrutura de pastas, nomes de módulos e bibliotecas exatas de áudio (ex.: `sounddevice`), hook de teclado e GUI (ex.: tkinter).
- Versões exatas e o modelo Opus-MT específico.
- Testes: unitários onde fizer sentido (glossário, filtros, fila). Também um modo de teste offline que lê `.wav` em vez do microfone e mede a latência de cada etapa.
- Como medir e expor VRAM/RAM usados durante a validação.

## Critérios de pronto

- Com o Rob Run aberto, segurar T, falar uma frase curta em PT e soltar faz a frase em inglês sair no CABLE Input em **≤1,5s** (medido) e tocar baixo no fone.
- Toque acidental no T ou gravação de silêncio não manda nada.
- Trocar entre modo 1 e 3 na janelinha funciona sem reiniciar.
- Editar o glossário tem efeito (no máximo após reiniciar).
- Uso de recursos dentro das metas, sem queda de FPS perceptível relatada pelo usuário.
