# Tradutor de voz para o Rob Run — versão em Rust para compartilhar

Data: 2026-12-03 · Status: rascunho para aprovação
Antecessor: [2026-12-03-tradutor-voz-robrun-design.md](2026-12-03-tradutor-voz-robrun-design.md) (versão Python, tag `v0.1-python`)
Teste de viabilidade: [../benchmarks/2026-12-03-spike-rust.md](../benchmarks/2026-12-03-spike-rust.md)

## 1. Por que

A versão Python funciona no PC do dono do projeto. Agora a ideia é **entregar para os amigos**: jogadores
brasileiros de Rob Run, com placa NVIDIA, que vão baixar, instalar e usar sozinhos. Nenhum deles vai abrir
PowerShell ou editar arquivo de configuração.

Um amigo já tem uma ferramenta parecida que usa APIs na nuvem. O que diferencia a nossa é
**confiabilidade e velocidade**: tudo roda no PC e a voz sempre sai, em cerca de meio segundo. Com a nossa,
não acontece de a voz falhar ou demorar.

Junto com o .exe vêm coisas novas, para o programa ficar divertido de usar:

- perfis de voz, com efeitos;
- soundboard;
- um botão para desligar a tradução e usar só os efeitos na própria voz.

O dono escolheu reescrever em Rust, sabendo que Python + interface web teria menos risco (ver §5).

## 2. Metas, não-metas e anti-metas

**Metas**

- Um instalador `.exe` para Windows que um amigo instala sozinho, seguindo as telas.
- Tradução PT→EN com a mesma qualidade da versão Python e tempo até a primeira voz igual ou menor (§9).
- Perfis de voz com efeitos (robô, rádio, eco, megafone, tom), trocáveis a qualquer momento por tecla.
- Tradução liga/desliga. Desligada, a voz do jogador vai ao vivo para o jogo, com os efeitos do perfil.
- Soundboard com poucos sons, cada um numa tecla.
- Interface bonita (layout "C" aprovado, §7) e janelinha de status por cima do jogo.

**Não-metas (agora)**

- Placas Intel (a versão AMD deve rodar nelas, mas não foi testada) e modo só no processador.
- O "modo 3" da versão Python (transcrever + glossário exato + tradutor Marian). O glossário continua como dica para o Whisper.
- Outras línguas, outros jogos, clonagem de voz, macOS/Linux.
- Atualização automática. Na v1, uma versão nova é reinstalada por cima.
- Assinatura digital do instalador (§10).
- Instalar o VB-Cable pelo programa. O jogador instala, e o programa guia e confere.

**Anti-metas (seria um fracasso mesmo funcionando)**

- Voz que falha sem aviso. Todo erro aparece na janela e na janelinha do jogo, dizendo o que fazer.
- Ficar mais lento que a versão Python.
- Fazer o jogo perder FPS de forma perceptível.
- Qualquer coisa que o anti-cheat do jogo (EasyAntiCheat) possa ver como interferência (§4).
- Som indo para o jogo sem o jogador querer. Isso inclui sons de teste e a própria voz quando o T não está apertado.

## 3. Quem usa e como

- **Durante a partida:** o jogador segura **T** e fala português. Ao soltar, a frase sai em inglês no chat de voz, com a voz e os efeitos do perfil ativo. **F6** passa para o próximo perfil. As teclas do soundboard (padrão Num1–Num9) tocam sons no chat. **Num0** para o som que estiver tocando. A janelinha no canto do jogo mostra o estado, o perfil ativo e a última frase enviada.
- **Tradução desligada:** enquanto o T está apertado, a voz do jogador vai ao vivo para o jogo, com os efeitos do perfil. Soltou o T, o microfone fecha.
- **Fora da partida:** na janela principal, o jogador cria e ajusta perfis ("Testar com minha voz" toca só no fone), adiciona sons arrastando arquivos e muda dispositivos e teclas na ⚙.

## 4. Restrições

- **Windows 10/11 64 bits, placa NVIDIA** com driver que suporte CUDA 12 (≥ 528). Recomendado: ≥ 6 GB de VRAM, porque o programa usa uns 1,7 GB e o jogo precisa do resto.
- **Anti-cheat:**
  - O programa **nunca** envia teclas nem mouse e não usa `SendInput`.
  - **Nunca** abre um handle do processo do jogo e não injeta nada.
  - Teclas são só lidas, com um hook de teclado de baixo nível ou consulta de estado, sem suprimir nada.
  - O "jogo em primeiro plano" é descoberto com `GetForegroundWindow` + `GetWindowThreadProcessId` + snapshot Toolhelp para obter o nome do executável, como na versão Python (`src/tradutor/foco.py`).
- **Áudio:** a voz chega ao jogo pelo VB-Cable ("CABLE Input" → o jogo escuta "CABLE Output", com o chat em "Sempre ligado"). O fone de monitoramento nunca pode ser o CABLE.
- **Código em inglês:** identificadores, comentários e commits. A interface fica em português do Brasil.
- **Arquivos:**
  - Modelos e dados do usuário em `%LOCALAPPDATA%\RobRunTranslator\`: perfis, sons, configurações e logs.
  - O instalador põe o programa em `Program Files` ou na pasta do usuário. Fica a critério do builder.
  - Na máquina do dono, o Claude roda virtualizado e não deve gravar em `%LOCALAPPDATA%`. Isso afeta só os scripts de desenvolvimento, não o programa.
- **Licenças:**
  - O espeak-ng (usado para gerar fonemas) é GPL-3 e vai como DLL separada.
  - Kokoro é Apache-2.0, whisper.cpp é MIT e o VB-Cable é *donationware* (não vai junto).
  - As DLLs de runtime do CUDA e do cuDNN podem ser redistribuídas com o app, conforme a EULA da NVIDIA.

## 5. Abordagens consideradas

1. **Python + interface em HTML/CSS (pywebview) + empacotador.** Aproveitava todo o motor que já funciona; era a recomendação. Contra: um .exe "de Python", maior por dentro.
2. **Python + Qt.** Mesmo motor, interface mais trabalhosa de deixar bonita.
3. **Reescrever em Rust (escolhida pelo dono).** O teste de viabilidade mostrou que dá:
   - tempo até a primeira voz de 444 / 493 / 954 ms, contra 577 / 640 / 1059 ms no Python;
   - fonemas idênticos aos do Python;
   - 1,7 GB de VRAM.

   O custo é reescrever áudio, teclas, interface e empacotamento.

## 6. Como é construído (decidido)

**Formato do app:** **Tauri 2**. O backend é Rust e a interface é HTML/CSS/JS. São duas janelas:

- **janela principal:** layout C;
- **janelinha de status:** sem borda, sempre por cima, transparente, que não captura cliques.

A interface usa HTML/CSS/JS puro, sem framework e sem Node.js como dependência de build. Pode ser revisto se ficar difícil de manter.

**Motor (backend):**

| Parte | Como | Observação |
|---|---|---|
| Fala → inglês | `whisper-rs` (whisper.cpp) com CUDA, modelo `ggml-medium-q8_0`, `translate`, idioma `pt`, greedy, sem contexto, sem timestamps, prompt inicial = dica do glossário | Igual ao teste. Usar o VAD (Silero) do whisper.cpp para cortar silêncio, como o `vad_filter` do Python |
| Texto → fonemas | `espeak-ng.dll` carregada em tempo de execução, mesmas regras do teste (pontuação preservada, acentos de tônica) | Código do teste em `%USERPROFILE%\.tts-robrun\spike-rust\src\espeak.rs` |
| Fonemas → voz | Kokoro v1.0 ONNX via `ort` com CUDA (arena `SameAsRequested`, busca de convolução `DEFAULT`, sem workspace máximo). Vozes de `voices-v1.0.bin` | 24 kHz, estilo pela contagem de tokens, como no teste |
| Áudio | WASAPI (`cpal` ou equivalente). Microfone → buffer; saídas persistentes para CABLE e fone, cada uma com um **mixer** (voz traduzida + soundboard + voz ao vivo) | Reamostragem conforme cada dispositivo |
| Efeitos | Cadeia de DSP por perfil: tom (pitch shift sem mudar a velocidade), robô (modulação em anel), rádio (passa-faixa + saturação + chiado leve), eco (atraso com realimentação), megafone (passa-faixa estreito + saturação) | Mesma cadeia para a voz traduzida (em bloco) e para a voz ao vivo (em tempo real) |
| Sons | Decodificar mp3/wav/ogg (`symphonia`), normalizar o volume e tocar no mixer | Toca junto com a voz, sem esperar |
| Teclas e foco | API do Windows, só leitura. Teclas só valem com o jogo em primeiro plano (configurável). Apertar fora do jogo é ignorado até soltar | Mesma regra da versão Python (`src/tradutor/tecla.py`) |

**Fluxo com tradução ligada:**

1. T apertado (jogo em foco): grava.
2. T solto: mais 200 ms de "cauda" na gravação.
3. Filtros: fala curta demais (< 0,4 s), corte em 20 s e lista de alucinações do Whisper. Portar de `src/tradutor/filtros.py`.
4. Whisper traduz.
5. O texto é dividido em trechos, para o primeiro tocar logo. Regra de `dividir_trechos`, mais um corte extra quando não há pontuação: ver §8.
6. Para cada trecho: Kokoro, efeitos do perfil e saída para o CABLE (volume 100%) e para o fone (volume padrão 30%).

As frases ficam numa fila, uma após a outra, como na versão Python.

**Fluxo com tradução desligada:** enquanto o T está apertado, o microfone passa ao vivo pela cadeia de efeitos e vai para o CABLE.

- Meta de atraso ≤ 50 ms, medida **dentro do programa**: do bloco chegar do microfone até ser escrito no CABLE. O buffer do VB-Cable e do jogo fica fora da conta.
- Se um pitch shift de boa qualidade não couber nos 50 ms, **ganha a velocidade**: usar um pitch shift de janela curta, com qualidade menor, na voz ao vivo. A voz traduzida, gerada em bloco, pode usar o de melhor qualidade. Escolha do autor, seguindo a prioridade do dono desde a v1: jogo fluindo > velocidade > qualidade.
- O monitoramento da própria voz no fone fica desligado por padrão, com opção na ⚙.
- Soltou o T, o fluxo fecha com um *fade* curto, para não estalar.

**Soundboard:** cada som tem uma tecla e vai para o CABLE e para o fone. Funciona com a tradução ligada ou desligada e não precisa do T. Um som novo interrompe o anterior. **Num0** para.

- **Clicar num botão do soundboard na janela** toca **só no fone**, como prévia. Só a tecla, com o jogo em foco, manda o som para o jogo. Escolha do autor, por causa da anti-meta "som indo para o jogo sem querer".
- **A v1 vem com o soundboard vazio.** O "＋ arrastar um .mp3" fica em destaque e o próprio jogador coloca os sons. Os nomes do rascunho (Buzina, Risada…) eram só exemplo: sons de meme não podem ser redistribuídos livremente. Escolha do autor.

**Perfis:**

- Cada perfil tem nome, emoji, voz Kokoro em inglês, velocidade, tom (semitons) e uma lista de efeitos com intensidade.
- Perfis padrão: **Michael** (`am_michael`, sem efeito), **Robô**, **Rádio** e **Esquilo** (tom fino).
- F6 passa para o próximo perfil, e a janelinha mostra qual ficou ativo.
- Ficam salvos num arquivo (JSON ou TOML) na pasta de dados.

**Glossário:** é uma lista "como eu falo → como sai em inglês", editada na ⚙. Vira a dica do Whisper (`"Gaming callouts: …"`), como no modo 1 do Python. O conteúdo inicial vem de `glossario.toml`.

## 7. Interface (aprovada nos rascunhos)

Os rascunhos estão em `.superpowers/brainstorm/` (`layout-c-v2.html` e `onboarding.html`).

**Janela principal, layout C** (estreita, ~380 px, vertical, tema escuro):

- No topo, o estado (pronto / gravando / traduzindo / enviando / ignorado / erro) e se o Rob Run está em foco.
- O botão **Tradução PT→EN**. Desligado, mostra "sua voz com efeitos".
- Uma fileira compacta de perfis, com a tecla F6 indicada e um link "✎ ajustar efeitos".
- O **soundboard em destaque**:
  - botões grandes, 3 por linha, cada um com emoji, nome e tecla;
  - o som tocando aparece com uma barra de progresso;
  - "＋ arrastar um .mp3" para adicionar;
  - o botão "■ Parar (Num0)".
- O último envio: a frase em inglês e a latência.

**Gaveta "ajustar efeitos":**

- Toma o lugar do soundboard.
- Tem a voz em inglês (com "▶ Ouvir") e a velocidade.
- Tem o tom e os efeitos com intensidade.
- O botão "🎤 Testar com minha voz" toca só no fone.
- Salvar.

**Janelinha no jogo:** mostra o estado, o perfil ativo e a última frase. Ela aparece com o jogo em janela sem bordas; em tela cheia exclusiva fica escondida, como hoje.

**⚙ Configurar:**

- dispositivos e volumes;
- teclas (falar, trocar perfil, parar som, sons);
- só com o jogo em foco (e o nome do executável);
- glossário;
- refazer a configuração inicial.

**Primeira vez (5 telas):**

1. **Checagem do PC:** placa NVIDIA, driver e espaço livre. Se estiver tudo certo, **começa o download dos modelos em segundo plano**. Sem NVIDIA, a mensagem é "Por enquanto o tradutor só funciona com placas NVIDIA" e o programa fecha.
2. **VB-Cable:** detecta o CABLE Input. Se faltar, mostra o passo a passo, um botão para abrir o site e o botão "Conferir de novo".
3. **Microfone e fone:** listas, medidor de volume do microfone e um som de teste no fone. A saída para o jogo é detectada.
4. **Rob Run e Windows:**
   - instruções do que mudar no jogo (Sempre ligado, entrada CABLE Output, sem supressão de ruído nem ganho automático);
   - aviso se a saída padrão do Windows for o CABLE;
   - as teclas padrão.
5. **Teste final:** segura T, fala e ouve a tradução **só no fone**. Antes, espera o download terminar.

## 8. Comportamentos que precisam estar certos

- **Primeiro trecho quando não há pontuação:** o teste mostrou que o whisper.cpp às vezes não põe vírgula. A frase longa saiu inteira de uma vez, e a Kokoro levou 537 ms. Se o primeiro trecho passar de ~12 palavras sem pontuação, cortar na fronteira de palavra mais próxima de 8. A meta da frase longa está no §9.
- **Erros visíveis:** se o modelo não carregar, o dispositivo sumir (fone desconectado), o CABLE sumir, a placa ficar sem memória ou um download falhar, aparece uma mensagem curta no estado e na janelinha, com o que fazer. Se o fone falhar, a voz continua indo para o jogo. O que não pode é o CABLE falhar sem aviso.
- **Downloads:**
  - retomam de onde pararam;
  - conferem SHA-256;
  - mostram progresso e funcionam com a internet caindo e voltando;
  - **depois de baixar, o programa funciona sem internet.**
- **Nada vai para o jogo sem querer:** "Testar com minha voz", "▶ Ouvir", o clique nos botões do soundboard e o teste final tocam só no fone. Voz ao vivo só com o T apertado e o jogo em foco.
- **Tecla presa:** se o Windows perder o "soltou T" (por exemplo, Alt+Tab no meio), a gravação termina sozinha no limite de 20 s ou quando o jogo sai de foco.

## 9. Metas de desempenho (medidas como no teste)

O tempo é medido de soltar o T até o primeiro trecho estar pronto. Mediana em 5 repetições, com o jogo aberto no menu, numa RTX 4060.

| Frase | Python (referência) | Meta Rust |
|---|---|---|
| curta (1,7 s) | 577 ms | ≤ 500 ms |
| média (3,6 s) | 640 ms | ≤ 550 ms |
| longa (6 s) | 1059 ms | ≤ 900 ms |

- **VRAM:** ≤ 2,0 GB acima da base.
- **Voz ao vivo:** atraso ≤ 50 ms.
- **FPS:** queda imperceptível no jogo durante uma partida, verificada pelo dono.

Um binário de benchmark (como o `scripts/benchmark.py`) mede tudo isso com os áudios de `tests/fixtures/`.

## 10. Distribuição

- **Instalador:** NSIS gerado pelo Tauri. Leva o programa, a interface, o `espeak-ng.dll` e os dados do espeak.
- **Sem assinatura digital na v1**, por decisão do dono. O Windows vai mostrar "O Windows protegeu o computador".
  - O README e a página de onde os amigos baixam explicam, com imagem: "Mais informações → Executar assim mesmo".
  - Também explicam o que fazer se o antivírus reclamar.
  - Pode ser revisto se o programa se espalhar.
- **Baixado na primeira vez**, para o instalador ficar pequeno, num total de ~2,9 GB:
  - modelo Whisper `ggml-medium-q8_0.bin` (785 MB, do repositório oficial do whisper.cpp no Hugging Face);
  - Kokoro `kokoro-v1.0.onnx` e `voices-v1.0.bin` (~340 MB, dos releases oficiais do kokoro-onnx);
  - ONNX Runtime GPU 1.22 e as DLLs de runtime do CUDA 12 e do cuDNN 9 (~1,7 GB). O whisper.cpp usa as mesmas `cudart`/`cublas`.
- **Mesma GPU para tudo:** o whisper.cpp é compilado para várias gerações de placa NVIDIA (RTX 20, 30, 40 e 50), não só para a do dono.

## 11. Organização e etapas

**Repositório:** proposta do autor, a critério do builder.

- O app Rust fica num workspace na raiz do repositório:
  - `crates/engine` (motor, sem interface, testável);
  - `app/` (Tauri, interface).
- O Python continua em `src/` até a versão Rust alcançar a mesma funcionalidade, e aí é removido. O histórico fica na tag `v0.1-python`.

**Etapas:** cada uma termina em algo que funciona.

1. **Motor equivalente ao Python:** tradução com T, foco do jogo, CABLE + fone, glossário, filtros e benchmark batendo o §9. A interface mínima mostra o estado.
2. **Perfis e efeitos:** cadeia de DSP, perfis padrão, F6, gaveta de efeitos e "Testar com minha voz".
3. **Tradução desligada (voz ao vivo)** e **soundboard**.
4. **Interface completa e janelinha no jogo.**
5. **Primeira vez, downloads e instalador.** Teste num PC "limpo" (de um amigo ou numa conta nova do Windows).

**Testes:**

- **Testes unitários** da lógica pura: divisão em trechos, filtros, regra das teclas e do foco, perfis (ler e salvar), mixer e propriedades dos efeitos (por exemplo, "tom +12 dobra a frequência de uma senoide").
- **Testes de GPU marcados à parte**, como no Python.
- **Benchmark** como critério de aceite da etapa 1.

## 12. Deixado para o builder

- A biblioteca exata de cada parte: crate de áudio, de pitch shift e de teclado. Precisam caber nas metas de latência e nas regras do anti-cheat.
- O formato dos arquivos de perfil, de configuração e de sons.
- O estilo visual final, dentro do layout aprovado: cores, fontes, ícones.
- Como as DLLs do CUDA, do cuDNN e do ONNX Runtime são empacotadas para download (um zip próprio ou pacotes oficiais) e onde ficam hospedadas.
- Como a interface conversa com o motor (comandos e eventos do Tauri).
