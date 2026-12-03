# Tradutor de voz PT→EN para o Rob Run — Plano de implementação

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Um programa local que, enquanto o usuário segura T, grava o português dele, traduz para inglês e toca a voz em inglês no VB-Cable (o microfone do jogo) e baixinho no fone.

**Architecture:** Há uma thread de trabalho FIFO que roda reconhecimento → tradução → síntese, e uma fila de reprodução separada. Assim a frase B traduz enquanto a A toca. A tradução fica atrás de um protocolo `Tradutor` com duas implementações: modo 1 (Whisper `translate`) e modo 3 (Whisper `transcribe` + glossário + Marian na CPU). A janela tkinter só recebe `Notificacao`s. O programa nunca envia input ao jogo.

**Tech Stack:** Python 3.12, faster-whisper (CTranslate2, CUDA 12/cuDNN 9 via pacotes pip `nvidia-*`), kokoro-onnx (onnxruntime CPU), ctranslate2 + sentencepiece (Marian), sounddevice, soundfile, soxr, numpy, pynput, nvidia-ml-py, tkinter, pytest.

**Spec:** `docs/superpowers/specs/2026-12-03-tradutor-voz-robrun-design.md`

## Global Constraints

- Sem PyTorch no ambiente do app. Torch só pode existir no venv temporário de conversão do Marian (Task 6), que é apagado depois.
- **Nada pesado dentro do OneDrive.** O venv fica em `%LOCALAPPDATA%\tts-robrun\venv`, os modelos em `%LOCALAPPDATA%\tts-robrun\modelos` e o cache do HuggingFace em `%LOCALAPPDATA%\tts-robrun\hf` (`HF_HOME`). Na pasta do projeto ficam só código, config e glossário.
- O programa **nunca** envia teclas/inputs ao jogo, não injeta nada e não lê memória. O pynput é usado só como listener, com `suppress=False`.
- A voz em português nunca vai para o CABLE. O CABLE só recebe a saída do TTS.
- Whisper: modelo padrão `large-v3`, `compute_type="int8_float16"`, `language="pt"`, `vad_filter=True`, `condition_on_previous_text=False`, `beam_size=1`.
- Kokoro na CPU, voz padrão `am_michael`, `lang="en-us"`, velocidade 1.0.
- Volume no CABLE 1.0; no fone, padrão 0.3.
- Tecla padrão `t`. Gravações com menos de 0.4s são ignoradas. A gravação para de acumular após 20s.
- Metas: ≤1,5s do soltar T até o primeiro som no CABLE; delta de VRAM no modo 1 ≤2,5GB; processo ≤~1,5GB de RAM.
- Prioridade quando apertar: jogo liso > velocidade > qualidade.
- **Downloads e instalações (winget, pip, modelos) precisam do OK do usuário no chat antes de rodar.** O executor informa o que vai baixar e o tamanho.
- Textos voltados ao usuário (janela, mensagens de erro, README) em português.

## Review Focus

1. **Auto-repeat do teclado ao segurar T.** O Windows repete o evento de "apertou". Isso tem que gerar uma única gravação. Teste em Task 8: `test_auto_repeat_gera_uma_gravacao`.
2. **Digitar no chat de texto do jogo ou tocar o T sem querer.** Gera gravações curtíssimas, que devem ser ignoradas sem chegar à GPU. Teste em Task 7: `test_gravacao_curta_e_ignorada_sem_chamar_tradutor`.
3. **Falar de novo enquanto a frase anterior ainda traduz/toca.** As frases saem na ordem, nenhuma se perde, e cada uma usa o modo que estava ativo quando T foi solto. Testes em Task 7: `test_frases_saem_em_ordem`, `test_modo_capturado_no_momento_do_soltar`.
4. **Dispositivo não encontrado** (Fifine desconectado, nome do fone diferente, CABLE ausente). O programa deve mostrar uma mensagem clara com a lista do que existe. Nunca pode cair silenciosamente em outro dispositivo para o CABLE. Testes em Task 1: `test_dispositivo_ausente_lista_opcoes`, `test_cable_vazio_e_erro`.
5. **Alucinação do Whisper em respiração/ruído** ("Thanks for watching", "Legendas pela comunidade Amara.org"). Deve ser descartada. Já um "obrigado" de verdade deve passar. Testes em Task 5: `test_alucinacao_sempre_descartada`, `test_obrigado_real_passa`.

---

## Estrutura de arquivos

```
tts-robrun/
  pyproject.toml          deps + config do pytest (pythonpath=src, marker gpu)
  config.toml             config do usuário (Task 1)
  glossario.toml          gírias PT→EN (Task 5)
  iniciar.bat             inicia o app com HF_HOME e o venv (Task 8)
  README.md               uso e problemas comuns (Task 8)
  scripts/
    instalar.ps1          cria o venv e instala deps (Task 0)
    baixar_kokoro.ps1     baixa o modelo e as vozes do Kokoro (Task 2)
    gerar_fixtures.py     gera os .wav de teste em PT com Kokoro (Task 2)
    benchmark.py          mede latência/VRAM com o jogo aberto (Task 4)
    converter_marian.ps1  converte Opus-MT para CTranslate2 (Task 6)
  src/tradutor/
    cuda_dlls.py          registra as DLLs CUDA dos pacotes nvidia-* (Task 0)
    audio_util.py         Audio, reamostrar, aplicar_volume (Task 1)
    config.py             Config, carregar_config (Task 1)
    dispositivos.py       listar/resolver dispositivos (Task 1)
    voz.py                Sintetizador (Kokoro) (Task 2)
    reconhecimento.py     Reconhecedor (faster-whisper) (Task 3)
    glossario.py          Glossario (Task 5)
    filtros.py            curto_demais, motivo_descarte (Task 5)
    traducao.py           Tradutor, TradutorDireto, TradutorMarian, MotorMarian (Task 6)
    pipeline.py           Pipeline, Notificacao (Task 7)
    audio_saida.py        ReprodutorDuplo, FilaReproducao (Task 7)
    gravador.py           Gravador (Task 8)
    tecla.py              ControladorTecla (Task 8)
    janela.py             Janela (tkinter) (Task 8)
    __main__.py           ligação de tudo + CLI (Task 8)
  tests/  (um test_<módulo>.py por módulo; fixtures/ com .wav)
```

---

### Task 0: Ambiente, git e CUDA funcionando

**Files:**
- Create: `pyproject.toml`, `.gitignore`, `scripts/instalar.ps1`, `src/tradutor/__init__.py`, `src/tradutor/cuda_dlls.py`
- Test: `tests/test_cuda.py`

**Interfaces:**
- Produces: `preparar_cuda() -> None` em `tradutor.cuda_dlls`. Deve ser chamada antes de importar `faster_whisper`/`ctranslate2`. Ela adiciona cada `site-packages/nvidia/*/bin` existente via `os.add_dll_directory` **e** no início do `PATH`. É idempotente.

- [ ] **Step 1:** Com OK do usuário: `winget install -e --id Python.Python.3.12` e `winget install -e --id Git.Git`. Desativar o alias da Store não é necessário, porque o script usa `py -3.12`. Verificar com `py -3.12 --version` → `Python 3.12.x` e `git --version`.
- [ ] **Step 2:** `git init` na pasta do projeto. Criar o `.gitignore` (`__pycache__/`, `*.pyc`, `.pytest_cache/`, `/saida/`) e o `pyproject.toml`:
  - deps: `faster-whisper`, `nvidia-cublas-cu12`, `nvidia-cudnn-cu12==9.*`, `kokoro-onnx`, `onnxruntime`, `sentencepiece`, `sounddevice`, `soundfile`, `soxr`, `numpy`, `pynput`, `nvidia-ml-py`, e `pytest` como extra `dev`
  - `[tool.pytest.ini_options] pythonpath=["src"]`, `markers=["gpu: precisa da GPU e dos modelos baixados"]`, `addopts="-m 'not gpu'"`
- [ ] **Step 3:** Criar o `scripts/instalar.ps1`. Ele cria o venv com `py -3.12 -m venv "$env:LOCALAPPDATA\tts-robrun\venv"` e roda `pip install -e ".[dev]"`. Rodar o script (com OK do usuário).
- [ ] **Step 4: Teste**

```python
@pytest.mark.gpu
def test_ctranslate2_enxerga_gpu():
    from tradutor.cuda_dlls import preparar_cuda
    preparar_cuda()
    import ctranslate2
    assert ctranslate2.get_cuda_device_count() >= 1

def test_preparar_cuda_idempotente():
    from tradutor.cuda_dlls import preparar_cuda
    preparar_cuda(); preparar_cuda()  # não levanta
```

- [ ] **Step 5:** Rodar `& "$env:LOCALAPPDATA\tts-robrun\venv\Scripts\python" -m pytest -m gpu tests/test_cuda.py -v`. Esperado: PASS. Rodar também sem `-m gpu`. Esperado: PASS.
- [ ] **Step 6:** Commit `chore: ambiente python, cuda e git`.

### Task 1: Áudio básico, config e dispositivos

**Files:**
- Create: `src/tradutor/audio_util.py`, `src/tradutor/config.py`, `src/tradutor/dispositivos.py`, `config.toml`
- Test: `tests/test_audio_util.py`, `tests/test_config.py`, `tests/test_dispositivos.py`

**Interfaces:**
- Produces:
  - `@dataclass(frozen=True) Audio(amostras: np.ndarray, taxa: int)`: float32, mono. Propriedade `duracao_s -> float`.
  - `reamostrar(audio: Audio, taxa: int) -> Audio` (soxr; retorna o mesmo objeto se a taxa já é igual).
  - `aplicar_volume(amostras: np.ndarray, volume: float) -> np.ndarray` (multiplica e faz clip em [-1, 1]).
  - `@dataclass(frozen=True) Config` com: `tecla: str, modo: int, entrada: str, cable: str, fone: str, volume_cable: float, volume_fone: float, modelo_whisper: str, modelo_whisper_modo3: str, compute_type: str, beam_size: int, arquivo_kokoro: Path, arquivo_vozes: Path, voz: str, velocidade: float, pasta_marian: Path, duracao_minima_s: float, duracao_maxima_s: float, limite_sem_fala: float, arquivo_glossario: Path`.
  - `carregar_config(caminho: Path) -> Config`. Usa `tomllib`, expande `%VAR%` nos caminhos com `os.path.expandvars` e resolve caminhos relativos a partir da pasta do arquivo. Levanta `ErroConfig(str)` se `modo ∉ {1, 3}`, se um volume estiver fora de [0, 1] ou se `cable` estiver vazio.
  - `@dataclass(frozen=True) Dispositivo(indice: int, nome: str, api: str, entradas: int, saidas: int, taxa_padrao: int)`.
  - `listar_dispositivos() -> list[Dispositivo]` (sounddevice).
  - `resolver_dispositivo(trecho: str, tipo: Literal["entrada","saida"], dispositivos: list[Dispositivo], padrao: int | None) -> Dispositivo`. Faz match por substring sem diferenciar maiúsculas, só entre dispositivos com canais do tipo pedido. A ordem de preferência por API é `"Windows WASAPI"`, `"Windows DirectSound"`, `"MME"`. `trecho == ""` retorna o `padrao`. Se nada bater, levanta `DispositivoNaoEncontrado(str)` com a mensagem "Não achei o dispositivo de {tipo} '{trecho}'. Disponíveis: …" listando os nomes únicos daquele tipo.

`config.toml` inicial (seções `[geral] [dispositivos] [volumes] [reconhecimento] [voz] [traducao] [filtros] [glossario]`):
- `tecla="t"`, `modo=1`
- `entrada="fifine"`, `cable="CABLE Input"`, `fone=""`
- volumes `1.0` / `0.3`
- `modelo_whisper` e `modelo_whisper_modo3` = `"large-v3"`, `compute_type="int8_float16"`, `beam_size=1`
- `arquivo_kokoro="%LOCALAPPDATA%/tts-robrun/modelos/kokoro/kokoro-v1.0.onnx"`, `arquivo_vozes=".../voices-v1.0.bin"`, `voz="am_michael"`, `velocidade=1.0`
- `pasta_marian="%LOCALAPPDATA%/tts-robrun/modelos/opus-mt-ROMANCE-en-ct2"`
- `duracao_minima_s=0.4`, `duracao_maxima_s=20`, `limite_sem_fala=0.6`
- `arquivo="glossario.toml"`

- [ ] **Step 1: Testes que falham**

```python
def test_reamostrar_muda_taxa_e_duracao_mantem():
    a = Audio(np.zeros(24000, np.float32), 24000)
    b = reamostrar(a, 48000)
    assert b.taxa == 48000 and abs(b.duracao_s - 1.0) < 0.01

def test_volume_faz_clip():
    assert aplicar_volume(np.array([0.8, -0.8], np.float32), 2.0).tolist() == [1.0, -1.0]

def test_carrega_config_do_repo():
    c = carregar_config(Path("config.toml"))
    assert c.tecla == "t" and c.modo == 1 and c.volume_fone == 0.3
    assert "%" not in str(c.arquivo_kokoro)

def test_modo_invalido(tmp_path):  # modo=2 → ErroConfig
def test_cable_vazio_e_erro(tmp_path):  # cable="" → ErroConfig

DISP = [Dispositivo(1,"CABLE Input (VB-Audio Virtual Cable)","MME",0,2,44100),
        Dispositivo(7,"CABLE Input (VB-Audio Virtual Cable)","Windows WASAPI",0,2,48000),
        Dispositivo(3,"Microfone (fifine Microphone)","Windows WASAPI",1,0,48000)]

def test_prefere_wasapi():
    assert resolver_dispositivo("cable input","saida",DISP,None).indice == 7

def test_ignora_tipo_errado():
    with pytest.raises(DispositivoNaoEncontrado): resolver_dispositivo("fifine","saida",DISP,None)

def test_dispositivo_ausente_lista_opcoes():
    with pytest.raises(DispositivoNaoEncontrado, match="CABLE Input"):
        resolver_dispositivo("headset xyz","saida",DISP,None)

def test_vazio_usa_padrao():
    assert resolver_dispositivo("","entrada",DISP,3).indice == 3
```

- [ ] **Step 2:** `pytest tests/test_audio_util.py tests/test_config.py tests/test_dispositivos.py -v`. Esperado: FAIL (imports).
- [ ] **Step 3:** Implementar as funções acima e criar o `config.toml`.
- [ ] **Step 4:** Rodar os mesmos testes. Esperado: PASS.
- [ ] **Step 5:** Commit `feat: config, dispositivos e utilitários de áudio`.

### Task 2: Voz em inglês (Kokoro) e fixtures de teste

**Files:**
- Create: `scripts/baixar_kokoro.ps1`, `src/tradutor/voz.py`, `scripts/gerar_fixtures.py`, `tests/fixtures/*.wav`
- Test: `tests/test_voz.py`

**Interfaces:**
- Consumes: `Audio` (Task 1).
- Produces: `Sintetizador(arquivo_modelo: Path, arquivo_vozes: Path, voz: str, velocidade: float)`. Tem `.sintetizar(texto: str, lang: str = "en-us", voz: str | None = None) -> Audio` (taxa 24000) e `.aquecer() -> None` (sintetiza "Ready." e descarta).
- Fixtures 16 kHz mono geradas com voz `pm_alex`, `lang="pt-br"`:
  - `pt_curta.wav`: "Tem um inimigo na esquerda."
  - `pt_media.wav`: "Ele tá com pouca vida, vamos empurrar agora pela direita."
  - `pt_longa.wav`: "Cuidado, tem dois caras escondidos atrás da caixa grande. Espera eu chegar e a gente entra junto."
  - `silencio.wav`: 1,5s de ruído branco com amplitude 0.002

- [ ] **Step 1:** Com OK do usuário, rodar o `baixar_kokoro.ps1`. Ele baixa `kokoro-v1.0.onnx` (~310MB) e `voices-v1.0.bin` (~27MB) de `https://github.com/thewh1teagle/kokoro-onnx/releases/download/model-files-v1.0/` para `%LOCALAPPDATA%\tts-robrun\modelos\kokoro\`, e pula os arquivos que já existem.
- [ ] **Step 2: Teste**

```python
@pytest.mark.gpu  # "gpu" = precisa de modelos baixados; Kokoro roda na CPU
def test_sintetiza_ingles(sintetizador):
    a = sintetizador.sintetizar("One enemy on the left.")
    assert a.taxa == 24000 and 0.5 < a.duracao_s < 5 and np.abs(a.amostras).max() > 0.05
```

- [ ] **Step 3:** `pytest -m gpu tests/test_voz.py -v`. Esperado: FAIL.
- [ ] **Step 4:** Implementar o `Sintetizador` com `kokoro_onnx.Kokoro(...).create(texto, voice=, speed=, lang=)`.
- [ ] **Step 5:** Rodar o teste. Esperado: PASS. Rodar `python scripts/gerar_fixtures.py`. Esperado: 4 arquivos em `tests/fixtures/`.
- [ ] **Step 6:** Commit `feat: síntese de voz com kokoro e fixtures em pt`.

### Task 3: Reconhecimento (faster-whisper)

**Files:**
- Create: `src/tradutor/reconhecimento.py`
- Test: `tests/test_reconhecimento.py`

**Interfaces:**
- Consumes: `Audio`, `reamostrar`, `preparar_cuda`.
- Produces:
  - `@dataclass(frozen=True) ResultadoAsr(texto: str, prob_sem_fala: float)`. `texto` vem sem espaços nas pontas. `prob_sem_fala` é a média de `no_speech_prob` dos segmentos, e vale 1.0 se não houver segmento.
  - `Reconhecedor(modelo: str, compute_type: str, beam_size: int, device: str = "cuda")`, com:
    - `.traduzir(audio: Audio, dica: str | None) -> ResultadoAsr` (`task="translate"`)
    - `.transcrever(audio: Audio, dica: str | None) -> ResultadoAsr` (`task="transcribe"`)
    - `.aquecer() -> None` (uma passada em 1s de silêncio para cada task)
  - O áudio é reamostrado para 16000 se precisar. A `dica` vai como `initial_prompt`. Os parâmetros fixos estão em Global Constraints.

- [ ] **Step 1: Testes** (`@pytest.mark.gpu`, fixture de módulo com `Reconhecedor("large-v3","int8_float16",1)`):

```python
def test_traduz_para_ingles(rec):
    r = rec.traduzir(ler_fixture("pt_curta.wav"), None)
    assert "enemy" in r.texto.lower() and "left" in r.texto.lower()

def test_transcreve_portugues(rec):
    r = rec.transcrever(ler_fixture("pt_curta.wav"), None)
    assert "inimigo" in r.texto.lower()

def test_silencio_tem_prob_alta_ou_texto_vazio(rec):
    r = rec.traduzir(ler_fixture("silencio.wav"), None)
    assert r.texto == "" or r.prob_sem_fala >= 0.6
```

- [ ] **Step 2:** `pytest -m gpu tests/test_reconhecimento.py -v`. Esperado: FAIL. O primeiro uso baixa ~3GB do HF; pedir OK antes e rodar com `HF_HOME=%LOCALAPPDATA%\tts-robrun\hf`.
- [ ] **Step 3:** Implementar.
- [ ] **Step 4:** Rodar. Esperado: PASS.
- [ ] **Step 5:** Commit `feat: reconhecimento e tradução direta com whisper`.

### Task 4: Benchmark com o jogo aberto (ponto de decisão)

**Files:**
- Create: `scripts/benchmark.py`

**Interfaces:**
- Consumes: `Reconhecedor`, `Sintetizador`, `carregar_config`. Com `--modo 3`, consome também `TradutorMarian` (Task 6). Antes da Task 6, rodar só `--modo 1`.
- CLI: `python scripts/benchmark.py --modo {1,3} --repeticoes 5 [--loop]`.
  - Lê a VRAM usada (pynvml, `nvmlDeviceGetMemoryInfo(h).used`) antes de carregar os modelos, depois de carregar e o pico durante as inferências, amostrando numa thread a cada 50ms.
  - Para cada fixture de fala, imprime a mediana e o máximo de `asr_ms`, `marian_ms` (só no modo 3), `tts_ms` e `total_ms`, mais o `delta_vram_mb` e o pico de RAM do processo (`PeakWorkingSetSize` via `ctypes` + `GetProcessMemoryInfo`, sem adicionar dependência).
  - `--loop` repete sem parar até Ctrl+C, para o usuário jogar com a carga ativa.

- [ ] **Step 1:** Implementar o script.
- [ ] **Step 2:** Com o Rob Run aberto numa partida/treino, pedir ao usuário que rode `python scripts/benchmark.py --modo 1 --repeticoes 5`. Critério:
  - `total_ms` máximo ≤ 1200 em `pt_media` e ≤ 1500 em `pt_longa`
  - `delta_vram_mb` pico ≤ 2500
  - RAM do processo ≤ 1500MB
- [ ] **Step 3:** O usuário joga ~3 minutos com `--loop` rodando e diz se sentiu queda de FPS/travadas.
- [ ] **Step 4:** Decidir, nesta ordem:
  - **(a)** Passou: manter `large-v3`.
  - **(b)** Falhou: testar `compute_type="int8"`.
  - **(c)** Ainda falha: trocar no `config.toml` para `modelo_whisper="medium"` e `modelo_whisper_modo3="large-v3-turbo"`, e medir de novo.
  - Registrar os números e a decisão em `docs/superpowers/benchmarks/2026-12-03-benchmark.md`.
- [ ] **Step 5:** Commit `perf: benchmark com jogo aberto e escolha de modelo`.

### Task 5: Glossário e filtros

**Files:**
- Create: `src/tradutor/glossario.py`, `src/tradutor/filtros.py`, `glossario.toml`
- Test: `tests/test_glossario.py`, `tests/test_filtros.py`

**Interfaces:**
- Produces:
  - `Glossario(termos: dict[str, str])` e `carregar_glossario(caminho: Path) -> Glossario` (tabela `[termos]` do TOML)
  - `.aplicar_pt(texto: str) -> str`: troca cada termo PT pelo termo EN direto no texto, sem diferenciar maiúsculas, só em fronteira de palavra, sempre o termo mais longo primeiro
  - `.dica_en() -> str | None`: `"Gaming callouts: " + ", ".join(valores EN únicos na ordem do arquivo)`, ou `None` se o glossário estiver vazio
  - `curto_demais(duracao_s: float, minimo: float) -> bool`
  - `motivo_descarte(texto: str, prob_sem_fala: float, limite: float) -> str | None`: retorna `"vazio"`, `"sem_fala"`, `"alucinacao"` ou `None`. O texto é normalizado (minúsculas, sem pontuação nas pontas, espaços colapsados) e comparado com:
    - `SEMPRE_DESCARTAR = {"thanks for watching", "thank you for watching", "subtitles by the amaraorg community", "legendas pela comunidade amaraorg", "obrigado por assistir"}`: sempre descarta
    - `SUSPEITAS = {"thank you", "thanks", "obrigado", "you", "bye", "tchau"}`: descarta só se `prob_sem_fala >= 0.3`
    - Qualquer texto com `prob_sem_fala >= limite` vira `"sem_fala"`
- `glossario.toml` inicial: `"tá low"="he's one shot"`, `"rusha"="push"`, `"rushar"="push"`, `"flanqueia"="flank"`, `"flanquear"="flank"`, `"recua"="fall back"`, `"cura"="heal"`, `"atrás de você"="behind you"`, `"tô sem bala"="I'm out of ammo"`, `"cobre"="cover me"`.

- [ ] **Step 1: Testes que falham**

```python
def test_aplica_mais_longo_primeiro():
    g = Glossario({"rusha":"push","rusha agora":"push now"})
    assert g.aplicar_pt("Rusha agora!") == "push now!"

def test_respeita_fronteira():
    assert Glossario({"cura":"heal"}).aplicar_pt("procura ele") == "procura ele"

def test_dica_vazia():   assert Glossario({}).dica_en() is None
def test_dica():         assert Glossario({"rusha":"push","rushar":"push"}).dica_en() == "Gaming callouts: push"

def test_curto():        assert curto_demais(0.39, 0.4) and not curto_demais(0.4, 0.4)
def test_vazio():        assert motivo_descarte("  ", 0.0, 0.6) == "vazio"
def test_sem_fala():     assert motivo_descarte("go left", 0.7, 0.6) == "sem_fala"
def test_alucinacao_sempre_descartada():
    assert motivo_descarte("Thanks for watching!", 0.0, 0.6) == "alucinacao"
    assert motivo_descarte("Legendas pela comunidade Amara.org", 0.0, 0.6) == "alucinacao"
def test_obrigado_real_passa():  assert motivo_descarte("Thank you.", 0.1, 0.6) is None
def test_obrigado_suspeito():    assert motivo_descarte("Thank you.", 0.35, 0.6) == "alucinacao"
def test_carrega_glossario_do_repo():  assert carregar_glossario(Path("glossario.toml")).aplicar_pt("tá low") == "he's one shot"
```

- [ ] **Step 2:** Rodar. Esperado: FAIL.
- [ ] **Step 3:** Implementar e criar o `glossario.toml`. O `aplicar_pt` usa uma regex única compilada com alternância ordenada por tamanho, `re.IGNORECASE` e fronteiras `(?<!\w)…(?!\w)`.
- [ ] **Step 4:** Rodar. Esperado: PASS.
- [ ] **Step 5:** Commit `feat: glossário e filtros contra alucinação`.

### Task 6: Tradutores (modo 1 e modo 3)

**Files:**
- Create: `src/tradutor/traducao.py`, `scripts/converter_marian.ps1`
- Test: `tests/test_traducao.py`

**Interfaces:**
- Consumes: `Reconhecedor`, `ResultadoAsr`, `Glossario`, `Audio`.
- Produces:
  - `@dataclass(frozen=True) ResultadoTraducao(pt: str | None, en: str, texto_reconhecido: str, prob_sem_fala: float)`
  - `class Tradutor(Protocol): def traduzir(self, audio: Audio) -> ResultadoTraducao`
  - `TradutorDireto(reconhecedor, glossario)`: chama `reconhecedor.traduzir(audio, glossario.dica_en())` e retorna `pt=None`, `en=texto_reconhecido=r.texto`
  - `MotorMarian(pasta: Path)`: `ctranslate2.Translator(pasta, device="cpu", compute_type="int8")` + `sentencepiece` com `source.spm`/`target.spm` da pasta. Tem `.traduzir_texto(texto: str) -> str`: encode em pedaços, acrescenta `"</s>"`, `translate_batch([...], beam_size=2)`, decode
  - `TradutorMarian(reconhecedor, glossario, marian: MotorMarian)`: `transcrever(audio, None)`, depois `pt = glossario.aplicar_pt(r.texto)` e `en = marian.traduzir_texto(pt)` (se `pt` estiver vazio, `en = ""`). `texto_reconhecido = r.texto`
- O `converter_marian.ps1` (com OK do usuário; baixa ~300MB do torch CPU e ~300MB do modelo):
  - cria um venv temporário em `%TEMP%\tts-robrun-conv` e instala `transformers torch sentencepiece ctranslate2` (torch via `--index-url https://download.pytorch.org/whl/cpu`)
  - roda `ct2-transformers-converter --model Helsinki-NLP/opus-mt-ROMANCE-en --output_dir <pasta_marian> --quantization int8 --copy_files source.spm target.spm`
  - apaga o venv temporário

- [ ] **Step 1: Testes que falham**

```python
class RecFalso:
    def __init__(self, texto, prob=0.0): self.texto, self.prob, self.chamadas = texto, prob, []
    def traduzir(self, audio, dica): self.chamadas.append(("traduzir", dica)); return ResultadoAsr(self.texto, self.prob)
    def transcrever(self, audio, dica): self.chamadas.append(("transcrever", dica)); return ResultadoAsr(self.texto, self.prob)

class MarianFalso:
    def traduzir_texto(self, t): return f"EN[{t}]"

def test_direto_passa_dica_e_nao_tem_pt():
    rec = RecFalso("Push now"); t = TradutorDireto(rec, Glossario({"rusha":"push"}))
    r = t.traduzir(AUDIO)
    assert r.pt is None and r.en == "Push now" and rec.chamadas == [("traduzir", "Gaming callouts: push")]

def test_marian_aplica_glossario_antes():
    r = TradutorMarian(RecFalso("Rusha agora"), Glossario({"rusha":"push"}), MarianFalso()).traduzir(AUDIO)
    assert r.pt == "push agora" and r.en == "EN[push agora]" and r.texto_reconhecido == "Rusha agora"

def test_marian_texto_vazio_nao_traduz():
    assert TradutorMarian(RecFalso(""), Glossario({}), MarianFalso()).traduzir(AUDIO).en == ""

@pytest.mark.gpu
def test_motor_marian_real(marian):
    assert "enemy" in marian.traduzir_texto("Tem um inimigo na esquerda.").lower()
```

- [ ] **Step 2:** Rodar `pytest tests/test_traducao.py -v`. Esperado: FAIL.
- [ ] **Step 3:** Implementar a `traducao.py`. Rodar `converter_marian.ps1`.
- [ ] **Step 4:** Rodar `pytest tests/test_traducao.py -v` e `pytest -m gpu tests/test_traducao.py -v`. Esperado: PASS. Se a saída do ROMANCE-en para as 3 frases das fixtures for ruim (sentido errado), trocar por `Helsinki-NLP/opus-mt-tc-big-itc-en` e registrar no benchmark.
- [ ] **Step 5:** Rodar `python scripts/benchmark.py --modo 3 --repeticoes 5` com o jogo aberto e registrar no doc de benchmark. Critério de latência: o mesmo da Task 4, com `+300ms` de tolerância.
- [ ] **Step 6:** Commit `feat: tradutores modo 1 e modo 3 (marian)`.

### Task 7: Pipeline e fila de reprodução

**Files:**
- Create: `src/tradutor/pipeline.py`, `src/tradutor/audio_saida.py`
- Test: `tests/test_pipeline.py`, `tests/test_audio_saida.py`

**Interfaces:**
- Consumes: `Tradutor`, `ResultadoTraducao`, `Sintetizador`, `Audio`, `aplicar_volume`, `reamostrar`, `curto_demais`, `motivo_descarte`, `Config`.
- Produces:
  - `ReprodutorDuplo(disp_cable: Dispositivo, disp_fone: Dispositivo, volume_cable: float, volume_fone: float)`. Tem `.tocar(audio: Audio, ao_iniciar: Callable[[], None] | None = None) -> None`: reamostra para a `taxa_padrao` de cada dispositivo, aplica o volume e toca nos dois ao mesmo tempo (um `sd.OutputStream` por dispositivo, cada um numa thread). Chama `ao_iniciar` uma vez, logo antes de escrever o primeiro bloco no CABLE, e bloqueia até os dois terminarem.
  - `FilaReproducao(reprodutor)`: uma thread daemon FIFO. Tem `.enfileirar(audio: Audio, ao_iniciar: Callable[[], None] | None) -> None`, `.aguardar() -> None` (`queue.join`) e `.parar() -> None`.
  - `@dataclass(frozen=True) Notificacao(estado: Literal["pronto","gravando","traduzindo","falando","ignorado","erro"], pt: str | None = None, en: str | None = None, latencia_ms: int | None = None, motivo: str | None = None)`
  - `Pipeline(tradutores: dict[int, Tradutor], sintetizador, fila: FilaReproducao, config: Config, notificar: Callable[[Notificacao], None], relogio: Callable[[], float] = time.monotonic)`. Atributo `modo: int`, que começa em `config.modo`. Métodos:
    - `.processar(audio: Audio, t_soltou: float) -> None`: captura `self.modo` **na chamada** e põe na fila de trabalho
    - `.aguardar() -> None`: espera a fila de trabalho e depois a `fila.aguardar()`
    - `.parar() -> None`
  - Worker, para cada item, nesta ordem:
    1. Se `curto_demais` → `ignorado(motivo="curto")`, sem chamar o tradutor.
    2. `traduzindo`, depois `tradutores[modo].traduzir`.
    3. Se `motivo_descarte(r.texto_reconhecido, r.prob_sem_fala, config.limite_sem_fala)` → `ignorado(motivo=…, pt=r.pt, en=r.en)`.
    4. `sintetizador.sintetizar(r.en)`, depois `fila.enfileirar(audio_en, ao_iniciar=…)`. O `ao_iniciar` notifica `falando(pt=r.pt, en=r.en, latencia_ms=round((relogio()-t_soltou)*1000))`.
    - Qualquer exceção vira `erro(motivo=str(e))` e o worker continua.

- [ ] **Step 1: Testes que falham** (`tests/test_pipeline.py` com fakes: tradutor que registra as chamadas e retorna um `ResultadoTraducao` configurável; sintetizador que retorna `Audio` de 0,1s; fila síncrona falsa que chama `ao_iniciar` e registra; relógio fake)

```python
def test_gravacao_curta_e_ignorada_sem_chamar_tradutor(): ...
    # áudio 0,2s → notificações == [Notificacao("ignorado", motivo="curto")], tradutor.chamadas == []
def test_fluxo_feliz_notifica_traduzindo_e_falando_com_latencia(): ...
    # relógio: t_soltou=10.0, relógio()=10.8 em ao_iniciar → falando(latencia_ms=800, en="One enemy left", pt=None)
def test_alucinacao_nao_toca(): ...
    # texto_reconhecido=en="Thanks for watching" → ignorado(motivo="alucinacao"), fila vazia
def test_frases_saem_em_ordem(): ...
    # processar A, B, C rapidamente com tradutor lento (sleep 0.05) → fila recebeu A, B, C nessa ordem
def test_modo_capturado_no_momento_do_soltar(): ...
    # processar(x) com modo=1; logo depois pipeline.modo = 3 → tradutores[1] foi usado para x
def test_erro_no_tradutor_nao_mata_worker(): ...
    # 1ª chamada levanta RuntimeError → erro(motivo="…"); 2ª frase chega a "falando"
```

`tests/test_audio_saida.py`: `test_fila_toca_em_ordem_e_aguardar_espera` (com reprodutor falso que registra). O `ReprodutorDuplo` real é verificado na Task 8 (manual).

- [ ] **Step 2:** `pytest tests/test_pipeline.py tests/test_audio_saida.py -v`. Esperado: FAIL.
- [ ] **Step 3:** Implementar.
- [ ] **Step 4:** Rodar. Esperado: PASS.
- [ ] **Step 5:** Commit `feat: pipeline com fila e notificações`.

### Task 8: Gravador, tecla, janela, app e validação no jogo

**Files:**
- Create: `src/tradutor/gravador.py`, `src/tradutor/tecla.py`, `src/tradutor/janela.py`, `src/tradutor/__main__.py`, `iniciar.bat`, `README.md`
- Test: `tests/test_tecla.py`, `tests/test_gravador.py`

**Interfaces:**
- Consumes: tudo o que foi produzido antes.
- Produces:
  - `Gravador(disp_entrada: Dispositivo, duracao_maxima_s: float)`: grava mono na `taxa_padrao` do dispositivo. Tem `.iniciar() -> None`, `.parar() -> Audio` (reamostrado para 16000; para de acumular ao chegar em `duracao_maxima_s`) e `._receber_bloco(bloco: np.ndarray) -> None` (callback, testável).
  - `ControladorTecla(tecla: str, ao_apertar: Callable[[], None], ao_soltar: Callable[[float], None], relogio=time.monotonic)`. Lógica pura em:
    - `.evento_apertou(nome: str)`: só a 1ª vez enquanto segurada
    - `.evento_soltou(nome: str)`: chama `ao_soltar(relogio())` só se estava segurada
    - Compara nomes sem diferenciar maiúsculas; T com Shift ou Caps conta como T.
    - `.iniciar()` liga o `pynput.keyboard.Listener(on_press, on_release, suppress=False)`; `.parar()` desliga.
  - `Janela(modo_inicial: int, ao_trocar_modo: Callable[[int], None])`:
    - Tk com `-topmost` e ~360×130, arrastável.
    - Linhas: estado (cor por estado), "entendi: …" (oculta quando `pt is None`), "enviei: …", "latência: N ms", e botões de modo "1 direto" / "3 glossário".
    - `.notificar(n: Notificacao)` é thread-safe (`queue.Queue` + `after(50)`). `.rodar()` inicia o `mainloop`.
  - `python -m tradutor [--config PATH] [--listar-dispositivos] [--wav ARQ] [--sem-audio]`:
    - `--listar-dispositivos` imprime índice, API, nome e canais, e sai.
    - `--wav` processa o arquivo pelo pipeline, imprime as notificações no console e sai. Com `--sem-audio`, usa uma fila que não toca nada.
    - Sem flags: `preparar_cuda` → config → resolve os 3 dispositivos (erro → mensagem clara e sai com código 1) → carrega e `aquecer()` os modelos, mostrando "carregando…" no console → janela → tecla → `mainloop`.
    - Os modelos Whisper iguais entre o modo 1 e o modo 3 compartilham a mesma instância de `Reconhecedor`.
  - `iniciar.bat` faz `set HF_HOME=%LOCALAPPDATA%\tts-robrun\hf` e roda `"%LOCALAPPDATA%\tts-robrun\venv\Scripts\python.exe" -m tradutor %*` a partir da pasta do projeto.

- [ ] **Step 1: Testes que falham**

```python
def test_auto_repeat_gera_uma_gravacao():
    a, s = [], []
    c = ControladorTecla("t", lambda: a.append(1), s.append, relogio=lambda: 5.0)
    for _ in range(10): c.evento_apertou("t")
    c.evento_soltou("t")
    assert a == [1] and s == [5.0]

def test_outras_teclas_ignoradas(): ...   # apertou/soltou "w" → nada
def test_maiuscula_conta(): ...           # "T" funciona
def test_soltar_sem_apertar_ignorado(): ...

def test_gravador_corta_no_maximo():
    g = Gravador(Dispositivo(0,"x","MME",1,0,16000), duracao_maxima_s=1.0)
    g._gravando = True
    for _ in range(30): g._receber_bloco(np.ones((1600,1), np.float32))  # 3s
    assert abs(g.parar().duracao_s - 1.0) < 0.01
```

- [ ] **Step 2:** Rodar. Esperado: FAIL.
- [ ] **Step 3:** Implementar os módulos, o `__main__.py`, o `iniciar.bat` e o `README.md`. O README cobre:
  - como iniciar
  - as configurações de voz do jogo da spec
  - deixar o jogo em **janela sem bordas** para a janelinha aparecer
  - fechar Chrome/Discord/launchers antes de jogar
  - se o T não for detectado com o jogo em foco, rodar o `iniciar.bat` como administrador
  - como editar o `glossario.toml` e o `config.toml`
- [ ] **Step 4:** Rodar `pytest -v`. Esperado: PASS. Rodar `pytest -m gpu -v` (todas as tasks). Esperado: PASS.
- [ ] **Step 5:** `iniciar.bat --wav tests/fixtures/pt_media.wav --sem-audio`. Esperado: no console aparecem `traduzindo`, depois `falando`, com `en` contendo "right" e latência impressa.
- [ ] **Step 6: Validação manual com o usuário**, com o Rob Run aberto (modo Sempre ligado, CABLE Output):
  1. Ele segura T, fala, solta. Ouve o inglês baixo no fone e a janelinha mostra "enviei" e a latência (≤1500ms).
  2. Um amigo/segunda conta, ou o "Escutar este dispositivo" do Windows no CABLE Output, confirma que só o inglês chega ao jogo.
  3. Toque rápido no T → "ignorado".
  4. Duas frases seguidas → saem em ordem.
  5. Trocar para o modo 3 na janela → aparece "entendi" em PT.
  6. Editar o glossário e reiniciar → o termo muda.
  7. Ele relata se houve queda de FPS.
- [ ] **Step 7:** Commit `feat: app completo com janela, tecla e gravação`.
