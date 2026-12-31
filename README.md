<p align="center">
  <img src="docs/readme/banner-pt.png" alt="Intacto: troque de Windows sem deixar nada para trás" width="100%">
</p>

<p align="center">
  <b>Português</b> · <a href="README.en.md">English</a>
</p>

<p align="center">
  <a href="https://github.com/SrTermax/intacto/releases/latest"><img src="https://img.shields.io/github/v/release/SrTermax/intacto?label=baixar&color=c2491c&style=flat-square" alt="Baixar"></a>
  <a href="https://github.com/SrTermax/intacto/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/SrTermax/intacto/ci.yml?branch=main&label=build&style=flat-square" alt="Build"></a>
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011-3a9c88?style=flat-square" alt="Windows 10 e 11">
  <img src="https://img.shields.io/badge/feito%20em-Rust-707c83?style=flat-square&logo=rust" alt="Feito em Rust">
  <a href="LICENSE"><img src="https://img.shields.io/badge/licen%C3%A7a-GPL--3.0-707c83?style=flat-square" alt="GPL-3.0"></a>
</p>

Trocar de Windows sempre custa caro: horas copiando pasta, entrar em tudo de novo, baixar aquele jogo enorme outra vez. E no fim sempre fica alguma coisa para trás: um save de jogo, uma senha, uma pasta esquecida.

**O Intacto troca o seu Windows sem formatar e sem deixar nada para trás.** Ele faz um backup com senha do que importa, cria um pendrive de boot com a ISO que você escolher, coloca o Windows novo no mesmo disco mantendo os jogos instalados e, no final, traz tudo de volta para o lugar.

<p align="center">
  <a href="https://github.com/SrTermax/intacto/releases/latest"><b>⬇ Baixar o Intacto</b></a> · grátis, sem instalar, um único programa
</p>

<!-- Para o vídeo tocar dentro da página: edite este README no github.com, arraste docs/readme/intacto.mp4
     para a caixa de texto e troque o bloco abaixo pelo link que o GitHub gerar. -->
<p align="center">
  <a href="https://srtermax.github.io/intacto/#pt"><img src="docs/readme/video-pt.jpg" alt="Assista ao vídeo de apresentação (1 min 50 s)" width="80%"></a>
</p>

## Como funciona

<p align="center"><img src="docs/readme/passos-pt.png" alt="1 Salve este PC, 2 Troque pelo pendrive, 3 Traga tudo de volta" width="100%"></p>

1. **Salve este PC.** O Intacto encontra sozinho seus documentos, o histórico dos navegadores, os logins dos apps e até os saves de jogos que não estão na nuvem. Você marca o que vai, escolhe onde guardar (pendrive, HD externo ou outro disco) e cria uma senha.
2. **Troque pelo pendrive.** O Intacto cria um pendrive de boot com a ISO do Windows 10 ou 11 que você escolher. Pelo pendrive, você escolhe qual Windows sai: o novo entra no lugar dele, no mesmo disco, sem formatar, e as bibliotecas da Steam e da Epic continuam instaladas.
3. **Traga tudo de volta.** No Windows novo, abra o backup com a senha e escolha o que volta. Arquivos, históricos e logins voltam para o lugar certo.

Quando tiver certeza de que está tudo certo, apague o Windows anterior para liberar o espaço.

## Por que dá para confiar

- **Nada é apagado na troca.** As pastas do Windows atual só mudam de nome e ficam guardadas em `Intacto.troca`, no mesmo disco. Se um passo falhar, o Intacto desfaz sozinho. Se faltar luz ou você mudar de ideia, é só ligar pelo pendrive e escolher voltar ao Windows anterior.
- **Backup trancado.** A senha passa pelo Argon2id e cada parte do backup é cifrada com ChaCha20-Poly1305. Arquivo trocado, adulterado ou cortado é sempre detectado. Você recebe um código de recuperação caso esqueça a senha.
- **Conferido arquivo por arquivo.** No fim do backup, tudo é lido de novo e comparado (BLAKE3) antes de você formatar ou trocar qualquer coisa.
- **Nada da Microsoft vem junto.** O pendrive é montado com a ISO oficial que você escolher.
- **Código aberto.** Dá para ler cada linha, compilar você mesmo e conferir o que o programa faz.

<details>
<summary><b>O que ele encontra e leva</b></summary>

- **Arquivos pessoais:** Área de Trabalho, Documentos, Imagens, Vídeos, Músicas, Downloads e qualquer pasta que você adicionar.
- **Navegadores:** Helium, Chrome, Edge, Brave, Vivaldi, Opera, Opera GX, Zen e Firefox (perfis, histórico, favoritos e extensões).
- **Apps:** Discord, Vencord, Spotify, Telegram, Figma, Obsidian, OBS Studio, Medal, FxSound, Flameshot, Raycast, Windows Terminal.
- **Programação:** VS Code, Cursor, Antigravity, Postman, DBeaver, MongoDB Compass, Git e GitHub, chaves SSH, npm, Cargo, Claude Code, Codex e Gemini CLI.
- **Jogos:** configuração da Steam, lista de jogos da Epic e saves locais (inclusive de jogos feitos na Unreal Engine).
- **Logins:** credenciais salvas no Gerenciador de Credenciais do Windows e chaves que o Windows prende à máquina, presas de novo ao Windows novo na restauração.

Os programas precisam ser instalados de novo: o backup traz uma página com o link de cada um.
</details>

<details>
<summary><b>Requisitos</b></summary>

- Windows 10 ou 11, 64 bits.
- Para o backup: um pendrive, HD externo ou outro disco que não vá ser formatado.
- Para trocar o Windows: uma ISO do Windows 10 (1809 ou mais novo) ou 11, de 64 bits, e um pendrive com espaço para a ISO mais uns 2 GB (normalmente 8 GB bastam). O pendrive é apagado.
- PC com UEFI. Criar o pendrive pede permissão de administrador.
</details>

<details>
<summary><b>Perguntas frequentes</b></summary>

**O Windows mostra "O Windows protegeu o computador".**
O programa ainda não tem assinatura digital paga. Clique em *Mais informações* e em *Executar assim mesmo*. Se preferir, compile você mesmo a partir do código.

**Meu disco está com BitLocker.**
Suspenda a proteção do BitLocker no Windows antes de trocar. O Intacto mostra o disco como trancado e não mexe nele.

**As senhas do Chrome vão junto?**
O Chrome, o Edge e o Brave prendem as senhas salvas ao Windows atual com uma proteção própria (App-Bound), que o Intacto não tenta quebrar. O perfil vai, mas sem as senhas salvas: use a sincronização da conta do navegador para elas.

**O disco não aparece no pendrive.**
PCs com RAID ou Intel VMD só mostram o disco com o driver da controladora.

**E se faltar luz no meio da troca?**
Cada passo é anotado antes de acontecer. Ligue de novo pelo pendrive e escolha *Voltar ao Windows anterior*.

**Posso usar em inglês?**
Sim. Clique na bandeira no topo da tela inicial. O pendrive abre no idioma de quem o criou.
</details>

<details>
<summary><b>Compilar do código</b></summary>

Precisa do [Rust](https://rustup.rs) e das Build Tools do Visual Studio (C++).

```powershell
git clone https://github.com/SrTermax/intacto
cd intacto
powershell -ExecutionPolicy Bypass -File tools\entrega.ps1   # gera dist\ com o Intacto.exe pronto
cargo test -p intacto                                       # testes do motor
```

O `tools\entrega.ps1` baixa o wimlib, compila com o runtime do C++ embutido (o exe abre num Windows recém-formatado) e junta as licenças de terceiros. Para gerar os créditos ele usa o [cargo-about](https://github.com/EmbarkStudios/cargo-about): `cargo install cargo-about --features cli`.

O código fica em duas partes: `src/` é o motor (backup, cofre, pendrive, troca) e `app/` é a interface em [Slint](https://slint.dev). Textos novos na tela precisam de tradução em `i18n/en.json`; o teste `cargo test -p intacto --test i18n` falha se faltar alguma.
</details>

## Licença

O Intacto é software livre sob a [GNU GPL-3.0](LICENSE): você pode usar, estudar, modificar e redistribuir, desde que versões modificadas continuem abertas sob a mesma licença.

## Créditos

O Intacto só existe graças a estes projetos de código aberto:

| Projeto | Para quê | Licença |
|---|---|---|
| [Rust](https://www.rust-lang.org) | Linguagem do programa | MIT / Apache-2.0 |
| [Slint](https://slint.dev) | Interface | GPL-3.0 |
| [wimlib](https://wimlib.net) | Ler e aplicar a imagem do Windows (vai junto, em `ferramentas/`) | GPL-3.0+ / LGPL-2.1+ |
| [RustCrypto](https://github.com/RustCrypto) (argon2, chacha20poly1305) | Senha e criptografia do backup | MIT / Apache-2.0 |
| [BLAKE3](https://github.com/BLAKE3-team/BLAKE3) | Conferência dos arquivos | CC0 / Apache-2.0 |
| [zstd](https://github.com/facebook/zstd) | Compressão | BSD-3-Clause |
| [rfd](https://github.com/PolyMeilex/rfd), [winit](https://github.com/rust-windowing/winit), [serde](https://serde.rs), [rayon](https://github.com/rayon-rs/rayon), [windows-sys](https://github.com/microsoft/windows-rs) | Diálogos, janela, dados, paralelismo e API do Windows | MIT / Apache-2.0 |

A lista completa, com as 281 bibliotecas e a licença de cada uma, está em [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md). O download traz os textos integrais em `THIRD-PARTY-LICENSES.html`.

**Vídeo de apresentação:** feito com [HyperFrames](https://hyperframes.heygen.com) e [GSAP](https://gsap.com), narração e trilha geradas com [ElevenLabs](https://elevenlabs.io), mixagem com [FFmpeg](https://ffmpeg.org). Logo do Rust © Rust Foundation ([CC-BY 4.0](https://creativecommons.org/licenses/by/4.0/)).

Windows, BitLocker, Edge e Visual Studio são marcas da Microsoft. Steam, Epic Games, Chrome e os demais nomes citados são marcas dos seus donos. O Intacto não tem ligação com nenhuma dessas empresas.

<p align="center"><sub>Feito por <a href="https://github.com/SrTermax">SrTermax</a></sub></p>
