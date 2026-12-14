<p align="center">
  <img src="./assets/phoenix-print.png" width="96" height="96" alt="">
</p>

<h1 align="center">Phoenix Print</h1>

<p align="center">
  <strong>Capture uma região da tela ou a janela em foco no Windows.</strong><br>
  Pressione <kbd>Print Screen</kbd> e arraste para selecionar uma área ou use <kbd>Alt</kbd> + <kbd>Print Screen</kbd> para capturar a janela com os cantos arredondados transparentes.
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Plataforma-Windows%2011%20x64-356FA3" alt="Plataforma: Windows 11 x64">
  <img src="https://img.shields.io/badge/Linguagem-Rust-B86C40" alt="Linguagem: Rust">
</p>

<p align="center">
  <a href="#build"><strong>Compilar e executar</strong></a> ·
  <a href="#gerar-o-instalador">Gerar o instalador</a> ·
  <a href="https://github.com/majestic-world/Phoenix-Print/issues">Relatar um problema</a>
</p>

## Build

Requisitos: Windows 11 x64, Rust com Cargo, ferramentas de compilação do Visual C++ (MSVC) e Windows SDK.

Na raiz do projeto, compile e execute o aplicativo:

```powershell
cargo build --locked --release
.\target\release\phoenix-print.exe
```

O Phoenix Print fica na bandeja do Windows. Cada captura é copiada para a área de transferência e salva em PNG na pasta **Capturas de Tela**. Use `Ctrl + V` para colar a imagem ou clique na prévia para abrir o arquivo.

No menu da bandeja, desmarque **Mostrar prévia após a captura** para ocultar a notificação com a imagem. A captura continua sendo copiada e salva.

Para iniciar o aplicativo ao entrar na sua conta, marque **Iniciar com o Windows** no menu da bandeja.

### Gerar o instalador

Com GNU Make e Inno Setup 6 instalados, execute:

```powershell
make dist
```

O comando compila a versão release e gera `dist/Phoenix Print Installer v<versão>.exe`. A versão vem do [Cargo.toml](./Cargo.toml).

### Publicar no GitHub

Além dos requisitos de build, use Git, PowerShell 7.4 ou superior e GitHub CLI (`gh`). Autentique-se com `gh auth login` em uma conta com permissão de escrita no repositório `origin`.

Atualize a versão em `Cargo.toml` e rode `cargo check` para sincronizar o `Cargo.lock`. Use `make deploy-preview` para gerar o instalador e conferir o destino, a tag e o anexo sem publicar. Faça commit das mudanças e envie a `main` ao GitHub.

```powershell
make deploy
```

O comando exige a `main` limpa e sincronizada com `origin/main`. Ele compila o aplicativo, gera o instalador, publica a release com notas automáticas e o instalador anexado e traz a nova tag `v<versão>` para o Git local. Uma versão como `0.2.0-rc.1` gera uma pré-release. Tags existentes não são sobrescritas.

O terminal mostra o progresso e a duração de cada etapa. Para desativar cores e animações, defina `$env:NO_COLOR = '1'`. A saída redirecionada para arquivo já usa texto simples.
