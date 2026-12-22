<a id="readme-top"></a>

[![Stargazers][stars-shield]][stars-url]
[![Issues][issues-shield]][issues-url]
[![Rust][rust-shield]][rust-url]

<br />
<div align="center">
  <a href="https://github.com/Nadizin/MP3-Tool">
    <img src="assets/icon.png" alt="Logo MP3 Tool" width="80" height="80">
  </a>

  <h3 align="center">MP3 Tool</h3>

  <p align="center">
    Baixe playlists do YouTube com capa 1:1, organize suas músicas na ordem original, preencha metadados automaticamente, verifique arquivos corrompidos e edite tags ID3v2.3.
    <br />
    <a href="https://github.com/Nadizin/MP3-Tool/releases"><strong>Baixar versão pronta »</strong></a>
    <br />
    <br />
    <a href="https://github.com/Nadizin/MP3-Tool/issues/new?labels=bug">Reportar Bug</a>
    &middot;
    <a href="https://github.com/Nadizin/MP3-Tool/issues/new?labels=enhancement">Sugerir Melhoria</a>
  </p>
</div>

<details>
  <summary>Índice</summary>
  <ol>
    <li>
      <a href="#sobre-o-projeto">Sobre o Projeto</a>
      <ul>
        <li><a href="#feito-com">Feito Com</a></li>
      </ul>
    </li>
    <li><a href="#capturas-de-tela">Capturas de Tela</a></li>
    <li>
      <a href="#comecando">Começando</a>
      <ul>
        <li><a href="#pre-requisitos">Pré-requisitos</a></li>
        <li><a href="#instalacao">Instalação</a></li>
      </ul>
    </li>
    <li><a href="#uso">Uso</a></li>
    <li><a href="#estrutura-do-projeto">Estrutura do Projeto</a></li>
    <li><a href="#licenca">Licença</a></li>
    <li><a href="#contato">Contato</a></li>
  </ol>
</details>

## Sobre o Projeto

O **MP3 Tool** (antigo *Organizador de MP3*) é uma central completa e autossuficiente para gerenciar músicas locais no **Windows**, **Linux** e **Android**, com **cada função separada em sua própria aba** e **tema claro e escuro**:

- **Baixar do YouTube**: Cole um link de playlist ou música avulsa, marque apenas as faixas desejadas (ou clique em **Só faltantes**) e acompanhe o progresso ao vivo. Baixa com **capa 1:1 recortada sem bordas pretas**, títulos limpos e **ID3v2.3**.
- **Organizar Datas**: Sincroniza a data de modificação dos seus arquivos locais com a ordem exata da playlist do YouTube / YouTube Music (motor otimizado e 100% assíncrono, sem travar a interface).
- **Preencher Metadados**: Detecta MP3s sem tags ou sem capa, busca automaticamente **Título, Artista, Álbum, Ano, Gênero, Nº da faixa e Capa 1:1 oficial** (via iTunes Search API e Deezer, com fallback pelo nome do arquivo), permite revisar/editar antes de salvar e preserva a data de modificação original.
- **Verificar Saúde**: Analisa sua pasta em paralelo (modo **Rápido** ou **Profundo**) detectando arquivos corrompidos, truncados, 0 bytes, sem capa, com capa retangular, sem tags ou duplicados, com quarentena segura para `_Corrompidos/`.
- **Editor & Capas (Desktop)**: Recorta em lote capas antigas retangulares para 1:1, limpa nomes de arquivos e permite edição rápida de tags ID3v2.3 com prévia real da capa.
- **Autossuficiente e Auto-atualizável**: Baixa e mantém `yt-dlp` e `FFmpeg` automaticamente no desktop; no Android já inclui `yt-dlp` + `FFmpeg` integrados com atualização em 1 clique.

Formatos aceitos: `.mp3`, `.m4a`, `.flac`, `.ogg`, `.opus`, `.wav`, `.aac` e `.wma`.

<p align="right">(<a href="#readme-top">voltar ao topo</a>)</p>

### Feito Com

* [![Rust][rust-shield]][rust-url]
* [![egui][egui-shield]][egui-url]
* **Kotlin + Jetpack Compose** (Android, Material 3)

<p align="right">(<a href="#readme-top">voltar ao topo</a>)</p>

## Capturas de Tela

> As imagens abaixo mostram o aplicativo real em modo de demonstração (`--demo`) com dados ilustrativos de exemplo.

### Baixar do YouTube
![Baixar do YouTube](docs/screenshots/01-baixar.png)

### Organizar Datas
![Organizar Datas](docs/screenshots/02-organizar.png)

### Preencher Metadados (Tema Escuro e Claro)
![Preencher Metadados - Tema Escuro](docs/screenshots/03-metadados.png)

![Preencher Metadados - Tema Claro](docs/screenshots/06-tema-claro.png)

### Verificar Saúde
![Verificar Saúde](docs/screenshots/04-saude.png)

### Editor & Capas
![Editor e Capas](docs/screenshots/05-editor.png)

<p align="right">(<a href="#readme-top">voltar ao topo</a>)</p>

## Começando

### Pré-requisitos

Para usar os binários prontos, não precisa instalar nada manualmente: o **MP3 Tool** gerencia `yt-dlp` e `FFmpeg` sozinho. Se quiser compilar do código-fonte:
- Rust (toolchain estável) e Cargo.

### Instalação

**Opção 1 - Baixar pronto (recomendado):**

Acesse [Releases](https://github.com/Nadizin/MP3-Tool/releases) e baixe o arquivo do seu sistema:
- Windows: `MP3Tool.exe` (portátil)
- Linux: `MP3Tool-x86_64.AppImage`
- Android: `MP3Tool.apk`

**Opção 2 - Compilar pelo código-fonte:**
```bash
git clone https://github.com/Nadizin/MP3-Tool.git
cd MP3-Tool
cargo run --release
```

<p align="right">(<a href="#readme-top">voltar ao topo</a>)</p>

## Uso

1. **Baixar do YouTube**: Cole o link da playlist ou vídeo, pressione `Enter` (ou clique em **Carregar faixas**), escolha quais baixar (ou **Só faltantes**) e clique em **Baixar**.
2. **Organizar Datas**: Cole a playlist, selecione a pasta local, clique em **Analisar pasta** e depois em **Sincronizar datas**.
3. **Preencher Metadados**: Escolha a pasta, clique em **Buscar metadados**, revise/edite na lateral direita se quiser e clique em **Aplicar**.
4. **Verificar Saúde**: Escolha a pasta, selecione o modo (**Rápido** ou **Profundo**) e clique em **Escanear pasta** para encontrar corrompidos, avisos e duplicados.
5. **Editor & Capas** (Desktop): Carregue sua pasta MP3 para recortar capas antigas em 1:1 em lote, limpar nomes de arquivos ou editar tags ID3v2.3.

<p align="right">(<a href="#readme-top">voltar ao topo</a>)</p>

## Estrutura do Projeto

```text
├── src/              # Motor em Rust (baixador, organizador, metadados, integridade, tags) e UI egui
├── docs/screenshots/ # Capturas de tela ilustrativas do app desktop
├── android/          # App Android (Kotlin + Compose Material 3 + youtubedl-android/FFmpeg + mp3agic)
├── assets/           # Ícones do aplicativo (.png e .ico)
├── packaging/        # Arquivos de empacotamento desktop (AppImage/SVG)
├── scripts/          # Scripts auxiliares de build
└── Cargo.toml        # Dependências e configuração do crate
```

<p align="right">(<a href="#readme-top">voltar ao topo</a>)</p>

## Licença

Projeto pessoal sem arquivo de licença definido no repositório. Consulte o autor antes de redistribuir.

<p align="right">(<a href="#readme-top">voltar ao topo</a>)</p>

## Contato

Nadizin - [GitHub](https://github.com/Nadizin)

Link do Projeto: [https://github.com/Nadizin/MP3-Tool](https://github.com/Nadizin/MP3-Tool)

<p align="right">(<a href="#readme-top">voltar ao topo</a>)</p>

<!-- MARKDOWN LINKS & IMAGES -->
[stars-shield]: https://img.shields.io/github/stars/Nadizin/MP3-Tool.svg?style=for-the-badge
[stars-url]: https://github.com/Nadizin/MP3-Tool/stargazers
[issues-shield]: https://img.shields.io/github/issues/Nadizin/MP3-Tool.svg?style=for-the-badge
[issues-url]: https://github.com/Nadizin/MP3-Tool/issues
[rust-shield]: https://img.shields.io/badge/Rust-000000?style=for-the-badge&logo=rust&logoColor=white
[rust-url]: https://www.rust-lang.org/
[egui-shield]: https://img.shields.io/badge/egui%20%2F%20eframe-FF6B35?style=for-the-badge
[egui-url]: https://github.com/emilk/egui
