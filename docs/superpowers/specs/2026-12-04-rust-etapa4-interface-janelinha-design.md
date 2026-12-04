# Etapa 4 — interface completa e janelinha no jogo

Data: 2026-12-04 · Status: aprovado pelo dono
Spec mãe: [2026-12-03-tradutor-rust-design.md](2026-12-03-tradutor-rust-design.md) (§7 Interface, §11 etapa 4)

## 1. Intenção

Os amigos nunca vão editar arquivo. Tudo o que hoje mora em `settings.toml` e `glossario.toml` precisa
ser mudado pela janela, **inclusive no meio da partida**. O dono hoje usa a janelinha da versão Python
para mudar configurações durante o jogo, mas ela fica sempre por cima e **tapa um pedaço do jogo**.

Esta etapa separa as duas coisas:

- **mudar configurações:** a janela principal, chamada por uma tecla por cima do jogo e escondida de
  novo com outra apertada;
- **ver o que está acontecendo:** uma janelinha que aparece só quando algo acontece e some sozinha.

## 2. Metas, não-metas e anti-metas

**Metas**

- Uma tecla (padrão **F7**, configurável) traz a janela principal para a frente do Rob Run. A mesma
  tecla, ou Esc, esconde a janela e o jogo volta a ter o foco.
- Tela **⚙ Configurar** com tudo o que hoje fica em `settings.toml` e o glossário. As mudanças valem
  na hora, sem reiniciar o app.
- O topo da janela mostra se o Rob Run está em foco.
- Janelinha no jogo que aparece e some (§5).

**Não-metas (agora)**

- "Refazer a configuração inicial" e as telas da primeira vez: etapa 5.
- Janelinha em tela cheia exclusiva. Lá nada aparece sem mexer no jogo (anti-cheat); fica escondida.
- Arrastar a janelinha ou escolher o canto dela pela interface.

**Anti-metas**

- A janelinha tapar o jogo quando nada está acontecendo.
- Qualquer coisa que o EasyAntiCheat veja como interferência: nada de enviar teclas ou mouse, abrir
  handle do processo do jogo ou injetar algo. Isso vale para a tecla de chamar a janela também (§4).
- Uma mudança de configuração que, por engano, mande som para o jogo, ou que deixe o app sem CABLE sem
  avisar.
- Perder FPS de forma perceptível por causa da janelinha.

## 3. Abordagens consideradas (para mudar configurações no meio da partida)

1. **Tecla que chama a janela principal por cima do jogo (escolhida pelo dono).** Uma tela só, a mesma
   de fora da partida, vem até o jogador.
2. **Só Alt+Tab.** Nada a construir. Mais lento, e alguns jogos minimizam ao perder o foco.
3. **Painel de configurações dentro da janelinha, clicável enquanto se segura uma tecla.** Na prática
   é o 1, com uma segunda interface para manter igual à principal.

## 4. A tecla de chamar a janela

- **Padrão F7**, trocável na ⚙ com a mesma captura de tecla do soundboard. Não pode repetir T, F6,
  a de parar nem as dos sons.
- **Com o jogo em foco:** apertou, a janela principal aparece na frente do jogo (sempre por cima
  enquanto aberta) e recebe o foco.
- **Com a janela do app em foco:** a tecla ou **Esc** escondem a janela. O Windows devolve o foco para a
  janela que estava antes, normalmente o jogo. O app **não** chama nada sobre a janela do jogo.
- Fora disso, a janela principal é uma janela comum: **deixa de ser sempre por cima** (hoje é).
- **Risco a testar primeiro:** o Windows pode não deixar um programa passar na frente da janela em
  foco. O builder testa antes de tudo (com o jogo aberto, junto com o dono):
  1. ler a tecla como as outras (só leitura) e chamar a janela;
  2. se o Windows recusar, registrar **só essa tecla** como atalho do app (`RegisterHotKey`). O Windows
     dá ao app o direito de vir para a frente, mas o jogo deixa de receber essa tecla. T, F6 e as teclas
     do soundboard continuam só lidas. **O dono precisa aprovar este caminho antes de ser usado**, porque
     ele dobra a regra "sem suprimir nada" da spec mãe (§4).
  Nunca: `SendInput`, simular Alt, ou `AttachThreadInput` com a thread do jogo.

## 5. Janelinha no jogo

Segunda janela do Tauri: sem borda, sempre por cima, transparente, não recebe cliques nem foco, e fica
fora da barra de tarefas. Fica no canto **superior direito** da tela onde o jogo está.

```
                                   ┌──────────────────────────┐
                                   │ ● gravando…   🎙 Michael  │
                                   └──────────────────────────┘
```

| Acontece | Mostra | Some |
|---|---|---|
| T apertado, tradução ligada | `● gravando…` + perfil | ao soltar |
| T apertado, tradução desligada | `● ao vivo` + perfil | ao soltar |
| Soltou T | `traduzindo…`, depois `→ <frase em inglês>` | 3 s depois da frase |
| Fala descartada | `ignorado (fala curta demais)` | 3 s |
| F6 | `🤖 Robô` | 2 s |
| Erro ou aviso | a mensagem, em vermelho (erro) ou amarelo (aviso) | 8 s |

- **Só aparece com o Rob Run em primeiro plano.** Se o jogo perde o foco, ela some na hora. Isso
  respeita a opção "só com o jogo em foco"; com ela desligada, aparece com qualquer janela em foco,
  menos a do próprio app.
- Some com um *fade* curto. Sem animação contínua: fora dos eventos ela fica escondida (`hide`), não
  só transparente, para não gastar GPU.
- Sons do soundboard não aparecem nela (escolha do autor: eles já se ouvem).
- Tempos e canto acima são escolha do autor.

## 6. ⚙ Configurar

Abre no lugar do conteúdo da janela, como a gaveta de efeitos, com "← voltar". Seções:

1. **Dispositivos:** microfone, saída para o jogo (CABLE) e fone (ou "nenhum"), em listas com os nomes
   do Windows; volume do CABLE e do fone; "ouvir minha voz ao vivo no fone".
2. **Teclas:** falar, trocar perfil, chamar a janela. Parar som e sons continuam no soundboard.
3. **Jogo:** "teclas só com o jogo em foco" e o nome do executável (`ROB RUN.exe`).
4. **Glossário:** lista "como eu falo → como sai em inglês", com adicionar e remover.
5. **Avançado:** fala mínima (s), limite de gravação (s) e sensibilidade a "sem fala", com explicação
   curta de cada um.

**Comportamento das mudanças:**

- Cada mudança é salva na hora (não há botão Salvar), em `settings.toml` e no glossário. Um valor
  recusado mostra o motivo e não muda nada.
- **Valem na hora:**
  - volumes, glossário (nova dica para o Whisper na próxima frase), teclas (a thread de teclas passa a
    vigiar as novas), opção de foco e executável, valores avançados;
  - **dispositivos:** reabre só o áudio (microfone e saídas), sem recarregar os modelos.
- **Trocar dispositivo é recusado enquanto o T está apertado** ("Solte o T antes de trocar"). Uma frase
  ou som tocando é cortado. Se o dispositivo novo não abrir, o app volta ao anterior e avisa; se nem
  o anterior abrir, o CABLE fica como erro visível na janela e na janelinha (nunca falha calado).
- O CABLE não pode ser escolhido como fone, e vice-versa (a lista já recusa).
- O arquivo `settings.toml` passa a ser escrito pelo app. Comentários que o dono escreveu à mão nele
  se perdem (escolha do autor; o README avisa).

## 7. O que muda na janela principal

- Barra do topo: estado + "Rob Run em foco" / "Rob Run fora de foco" + botão ⚙.
- Janela não é mais sempre por cima (§4).
- A barra de baixo mostra também a tecla de chamar a janela.

## 8. Como saber que funcionou

- Testes do motor: salvar e reler `settings.toml` e glossário, recusas (tecla repetida, CABLE como fone,
  volume fora da faixa), troca de teclas na thread de teclas, regras de quando a janelinha aparece e
  some (lógica pura, sem janela).
- Harness da interface (como na etapa 3) para a ⚙ e a janelinha.
- **Teste do dono no jogo:** F7 traz a janela e Esc devolve o jogo; trocar o fone e o microfone no meio
  da partida; a janelinha aparece e some sem tapar o jogo; FPS sem queda perceptível.

## 9. Deixado para o builder

- Como a janelinha é posicionada (monitor do jogo, escala de DPI) e como fica fora do Alt+Tab.
- Como o motor reabre o áudio (trocar o `MixPlayer`/saídas ou recriar a parte de áudio inteira).
- Se a ⚙ é uma tela rolável só ou abas.
- O visual, dentro do tema atual.
