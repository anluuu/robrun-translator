# Como instalar o Tradutor Rob Run

Você fala português no microfone e o time ouve em inglês, numa voz de robô.

## Qual instalador?

Na página de [Releases](https://github.com/anluuu/robrun-translator/releases) há dois instaladores. Baixe o da sua placa de vídeo:

| Sua placa | Baixe | Precisa |
|---|---|---|
| **NVIDIA** (GTX 16, RTX 20 ou mais nova) | `Tradutor Rob Run_0.2.0_x64-NVIDIA-setup.exe` | driver NVIDIA em dia; uns **6 GB livres** no disco C: |
| **AMD** (Radeon) | `Tradutor Rob Run_0.2.0_x64-AMD-setup.exe` | driver AMD em dia; uns **3 GB livres** no disco C:. A voz sai um pouco mais lenta que na NVIDIA. |
| Intel | `...-AMD-setup.exe` deve funcionar, mas não foi testado | |

Não sabe qual é a sua? Abra o instalador que achar certo: a primeira tela confere a placa e, se for a outra, diz qual instalador usar.

## O que você precisa

- A placa de vídeo e o espaço da tabela acima.
- **VB-Cable**: um cabo de áudio virtual gratuito, que leva a voz traduzida até o jogo. O programa mostra o link e o passo a passo na primeira vez.
- Internet na primeira vez: o programa baixa os modelos de voz e os arquivos da placa (uns **2,8 GB** na NVIDIA, **1,2 GB** na AMD). Depois disso funciona sem internet.

## Instalar

1. Abra o instalador da sua placa (`...-NVIDIA-setup.exe` ou `...-AMD-setup.exe`).
2. O Windows deve mostrar **"O Windows protegeu o computador"**. Isso aparece porque o programa não é assinado (custa caro), não porque tem vírus. Clique em **Mais informações** e depois em **Executar assim mesmo**.
3. Siga o instalador. Ele não pede senha de administrador e instala só para o seu usuário.
4. Abra o **Tradutor Rob Run** pelo menu Iniciar. As telas da primeira vez conferem o seu PC, baixam os arquivos, ajudam a instalar o VB-Cable, escolhem o microfone e o fone e fazem um teste.

## Se o antivírus reclamar

Alguns antivírus desconfiam de programas novos que leem o teclado (o tradutor precisa saber quando você segura o **T**). O programa só **lê** as teclas: não aperta nada no jogo, não mexe no processo do jogo e não manda nada para a internet depois de baixar os arquivos. Se o antivírus bloquear, coloque a pasta `%LOCALAPPDATA%\Tradutor Rob Run` nas exceções dele.

## Desinstalar

Configurações do Windows → Aplicativos → **Tradutor Rob Run** → Desinstalar. Marque **"Excluir dados do aplicativo"** para apagar também os arquivos baixados.

Para trocar de instalador (trocou de placa, por exemplo), basta instalar o outro por cima: na primeira vez que abrir, ele baixa só o que falta para a placa nova.
