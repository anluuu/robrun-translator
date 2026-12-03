# Benchmark — 2026-12-03

PC: Ryzen 7 5700X, RTX 4060 8GB, 16GB RAM. Rob Run aberto (no menu) durante todas as medições.
"total" = do fim da fala até o primeiro trecho de voz pronto para tocar (mediana/máximo de 5 repetições, em ms).
Metas: ≤1200 ms (frases curta/média), ≤1500 ms (longa), delta de VRAM ≤2500 MB, RAM em uso ≤1500 MB.

| Configuração | curta | média | longa | Δ VRAM | RAM em uso | Resultado |
|---|---|---|---|---|---|---|
| large-v3 + voz CPU (frase inteira) | 1112/1947 | 1364/1384 | 2738/2903 | 2303 | ~1170 | ❌ latência |
| large-v3 + voz CPU (por trechos, aquecimento real) | 1197/1213 | 1177/1227 | 2065/2101 | 2283 | ~1170 | ❌ latência |
| large-v3 + voz GPU | 739/753 | 755/797 | 1172/1244 | **2647** | 1377 | ❌ VRAM |
| **medium + voz GPU (modo 1)** | **498/587** | **558/619** | **877/907** | **2138** | **1334** | ✅ |
| medium + voz GPU (modo 3, Marian) | 580/694 | 692/767 | 1023/1062 | 1898 | 1430 | ✅ |
| medium + voz CPU (pedido na revisão) | 927/951 | 933/946 | 1716/1726 | 1248 | 1326 | ❌ longa (plano B se o FPS cair) |

Experimentos sem efeito: `compute_type="int8"` (igual a `int8_float16`) e threads do onnxruntime para o Kokoro na CPU.
Ganhos aplicados: `without_timestamps=True` (−100 ms no Whisper), aquecimento sem VAD, voz por trechos, voz na GPU com workspace do cuDNN reduzido (+865 MB em vez de +1,2 GB).

Traduções (modo 1, medium):
- "Tem um inimigo na esquerda." → "There's an enemy on the left"
- "Ele tá com pouca vida, vamos empurrar agora pela direita." → "he's low on health, let's push now on the right"
- frase longa → "Be careful, there are two guys hiding behind the big box, wait for me to arrive and we'll go in together."

Modo 3 (Marian) traduz pior a média ("He's short of life. Let's push him right now."), mas aplica o glossário de forma exata.

**Decisão** (prioridade do usuário: jogo > velocidade > qualidade): `medium` nos dois modos (o mesmo modelo carregado uma vez) + voz na GPU.
**Pendente:** jogar uma partida com `benchmark.py --loop` rodando para confirmar que o FPS não cai.
