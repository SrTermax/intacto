# Contribuindo com o Intacto

**Português** · [English below](#english)

Obrigado por querer ajudar! Bug, ideia, tradução ou código: tudo é bem-vindo.

## Antes de abrir uma issue
- Procure nas [issues](https://github.com/SrTermax/intacto/issues) se alguém já relatou o mesmo problema.
- Para bugs, diga a versão do Intacto, o Windows (10 ou 11, e a versão) e em que tela aconteceu.
- **Nunca** cole sua senha, o código de recuperação ou arquivos do seu backup na issue.

## Compilar
Precisa do [Rust](https://rustup.rs) e das Build Tools do Visual Studio (C++).

```powershell
cargo test -p intacto          # testes do motor
cargo run -p intacto-app       # abre o app
powershell -ExecutionPolicy Bypass -File tools\wimlib.ps1   # baixa o wimlib, necessário para o pendrive e a troca
```

`tools\entrega.ps1` gera a versão final em `dist\`.

## Onde fica cada coisa
- `src/`: o motor (procura de arquivos, cofre criptografado, pendrive, troca do Windows)
- `app/`: a interface em [Slint](https://slint.dev) (`app/ui/*.slint`)
- `i18n/en.json`: a tradução para inglês de todo texto que aparece na tela
- `tests/`: testes de ponta a ponta do backup, da troca e das traduções

## Regras do código
- **Texto novo na tela precisa de tradução** em `i18n/en.json`. O teste `cargo test -p intacto --test i18n` falha se faltar alguma. Textos internos, que nunca aparecem na tela, vão em `i18n/ignorar.json`.
- Código e comentários são em português.
- Nada pode apagar dados do usuário sem um caminho de volta: a troca só renomeia e registra cada passo.
- Rode `cargo test -p intacto` antes de abrir o pull request. A CI roda os mesmos testes.

## Pull requests
1. Faça um fork e crie um branch a partir do `main`.
2. Uma mudança por pull request, com uma descrição curta do que muda e por quê.
3. Ao enviar código, você concorda em licenciá-lo sob a [GPL-3.0](LICENSE), a mesma licença do projeto.

---

<a id="english"></a>
## English

Thanks for wanting to help! Bugs, ideas, translations and code are all welcome.

- **Issues:** search first; for bugs include the Intacto version, your Windows version and the screen where it happened. **Never** paste your password, recovery code or backup files.
- **Build:** you need [Rust](https://rustup.rs) and the Visual Studio C++ Build Tools. Run `cargo test -p intacto` for the engine tests and `cargo run -p intacto-app` to open the app. `tools\wimlib.ps1` downloads wimlib, needed for the USB drive and the swap.
- **Layout:** `src/` is the engine, `app/` the Slint UI, `i18n/en.json` the English translation, `tests/` the end-to-end tests.
- **Rules:** every new on-screen string needs an entry in `i18n/en.json` (`cargo test -p intacto --test i18n` enforces it). Source code and comments are in Portuguese. Nothing may delete user data without a way back.
- **Pull requests:** fork, branch from `main`, one change per PR. Contributions are licensed under the [GPL-3.0](LICENSE).
