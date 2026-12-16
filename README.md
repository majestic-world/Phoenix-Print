<p align="center">
  <img src="./assets/phoenix-print.png" width="96" height="96" alt="">
</p>

<h1 align="center">Phoenix Print</h1>

<p align="center">
  <img src="https://img.shields.io/badge/Plataforma-Windows%2011%20x64-356FA3" alt="Plataforma: Windows 11 x64">
  <img src="https://img.shields.io/badge/Linguagem-Rust-B86C40" alt="Linguagem: Rust">
</p>

- **Print Screen** — escolha **Print** (padrão) ou **Extrair texto** na barra e arraste para selecionar uma região. A barra some ao iniciar o arrasto. Pressione **Esc** para cancelar.
- **Alt + Print Screen** — capture a janela em foco.

Cada captura de imagem vai para a área de transferência e é salva em PNG na pasta **Capturas de Tela**. Clique na prévia para abrir o arquivo.

**Extrair texto** usa o OCR do Windows no próprio computador e copia o texto reconhecido, sem salvar uma imagem. O reconhecimento usa os idiomas de OCR instalados no Windows. Se precisar de outro idioma, confira **Configurações > Hora e idioma > Idioma e região**.

Na bandeja, você pode desativar as prévias, ativar **Iniciar com o Windows** ou **Verificar atualizações**. Se houver uma versão estável mais nova, o Phoenix Print baixa o instalador do GitHub e pede confirmação antes de abri-lo.

## Compilar

Requisitos: GNU Make, Rust com Cargo, MSVC e Windows SDK.

```powershell
make build
```

<details>
<summary>Instalador e publicação</summary>

Com o Inno Setup 6 instalado, rode `make dist` para gerar `dist/PhoenixPrint-Setup.exe`.

Para publicar, use Git, PowerShell 7.4+ e GitHub CLI autenticado (`gh auth login`).

1. Atualize a versão em `Cargo.toml` e rode `cargo check`.
2. Confira a release com `make deploy-preview` sem publicar.
3. Faça commit e push na `main`. Com a branch limpa e sincronizada, rode `make deploy`.

</details>

[Relatar um problema](https://github.com/majestic-world/Phoenix-Print/issues)
