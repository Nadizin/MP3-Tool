<a id="readme-top"></a>

[![Stargazers][stars-shield]][stars-url]
[![Issues][issues-shield]][issues-url]
[![Rust][rust-shield]][rust-url]

<br />
<div align="center">
  <a href="https://github.com/Nadizin/organizador-de-mp3">
    <img src="assets/icon.png" alt="Logo MP3 Tool" width="80" height="80">
  </a>

  <h3 align="center">MP3 Tool</h3>

  <p align="center">
    Baixe playlists do YouTube com capa 1:1, organize suas músicas na ordem original, verifique arquivos corrompidos e edite tags ID3v2.3.
    <br />
    <a href="https://github.com/Nadizin/organizador-de-mp3/releases"><strong>Baixar versão pronta »</strong></a>
    <br />
    <br />
    <a href="https://github.com/Nadizin/organizador-de-mp3/issues/new?labels=bug">Reportar Bug</a>
    &middot;
    <a href="https://github.com/Nadizin/organizador-de-mp3/issues/new?labels=enhancement">Sugerir Melhoria</a>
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

O **MP3 Tool** (antigo *Organizador de MP3*) é uma central completa e autossuficiente para quem gerencia músicas em MP3 localmente no **Windows**, **Linux** ou **Android**:

- **Baixar do YouTube / YouTube Music**: Cole um link de playlist ou música avulsa, marque apenas as faixas desejadas (ou clique em **Só Faltantes**) e acompanhe o progresso ao vivo.
- **Capa do Álbum 1:1 sem bordas pretas**: Cada capa baixada é recortada automaticamente para formato quadrado (1:1), removendo barras pretas de letterbox/pillarbox, e salva em **ID3v2.3** para aparecer corretamente no Windows Explorer, Android e players automotivos.
- **Títulos e Nomes Limpos**: Remove automaticamente tags como `(Official Video)`, `[xxxxxxxxxxx]`, `- Topic` e `VEVO`, mantendo artista, título, álbum, ano e número da faixa organizados.
- **Organizador de Datas**: Sincroniza a data de modificação dos seus arquivos locais com a ordem exata da playlist (motor de pareamento otimizado e 100% assíncrono, sem travar a interface).
- **Verificador de Saúde (Corrompidos & Duplicados)**: Analisa sua pasta em paralelo (modo **Rápido** ou **Profundo**) detectando arquivos corrompidos, truncados, 0 bytes, sem capa, com capa retangular, sem tags ou duplicados — com quarentena segura para `_Corrompidos/`.
- **Biblioteca & Tags (Desktop)**: Recorta em lote capas antigas que estão retangulares para 1:1, limpa nomes de arquivos com preview e permite edição rápida de tags ID3v2.3 e troca de capa.
- **Autossuficiente e Auto-atualizável**: Baixa e mantém `yt-dlp` e `FFmpeg` automaticamente no desktop; no Android já inclui `yt-dlp` + `FFmpeg` integrados com atualização em 1 clique.

Formatos aceitos: `.mp3`, `.m4a`, `.flac`, `.ogg`, `.opus`, `.wav`, `.aac` e `.wma`.

<p align="right">(<a href="#readme-top">voltar ao topo</a>)</p>

### Feito Com

* [![Rust][rust-shield]][rust-url]
* [![egui][egui-shield]][egui-url]
* **Kotlin + Jetpack Compose** (Android)

<p align="right">(<a href="#readme-top">voltar ao topo</a>)</p>

## Começando

### Pré-requisitos

Para usar os binários prontos, não precisa instalar nada manualmente — o **MP3 Tool** gerencia `yt-dlp` e `FFmpeg` sozinho. Se quiser compilar do código-fonte:
- Rust (toolchain estável) e Cargo.

### Instalação

**Opção 1 — Baixar pronto (recomendado):**

Acesse [Releases](https://github.com/Nadizin/organizador-de-mp3/releases) e baixe o arquivo do seu sistema:
- Windows: `MP3Tool.exe` (portátil)
- Linux: `MP3Tool-x86_64.AppImage`
- Android: `MP3Tool.apk`

**Opção 2 — Compilar pelo código-fonte:**
```bash
git clone https://github.com/Nadizin/organizador-de-mp3.git
cd organizador-de-mp3
cargo run --release
```

<p align="right">(<a href="#readme-top">voltar ao topo</a>)</p>

## Uso

1. **Baixar (YouTube)**: Cole o link da playlist ou vídeo, clique em **Carregar Faixas**, escolha quais baixar (ou **Só Faltantes**) e clique em **Baixar**.
2. **Organizar Datas**: Cole a playlist, selecione a pasta local, clique em **1. Analisar Playlist & Pasta** e depois em **2. Sincronizar Datas**.
3. **Verificar Saúde**: Escolha a pasta, selecione o modo (**Rápido** ou **Profundo**) e clique em **Escanear Pasta** para encontrar corrompidos, avisos e duplicados.
4. **Biblioteca & Tags** (Desktop): Carregue sua pasta MP3 para recortar capas antigas em 1:1 em lote, limpar nomes de arquivos ou editar tags ID3v2.3.

<p align="right">(<a href="#readme-top">voltar ao topo</a>)</p>

## Estrutura do Projeto

```text
├── src/         # Motor em Rust (baixador, organizador, integridade, tags) e interface egui
├── android/     # App Android (Kotlin + Compose + youtubedl-android/FFmpeg)
├── assets/      # Ícones do aplicativo (.png e .ico)
├── packaging/   # Arquivos de empacotamento desktop (AppImage/SVG)
├── scripts/     # Scripts auxiliares de build
└── Cargo.toml   # Dependências e configuração do crate
```

<p align="right">(<a href="#readme-top">voltar ao topo</a>)</p>

## Licença

Projeto pessoal sem arquivo de licença definido no repositório. Consulte o autor antes de redistribuir.

<p align="right">(<a href="#readme-top">voltar ao topo</a>)</p>

## Contato

Nadizin - [GitHub](https://github.com/Nadizin)

Link do Projeto: [https://github.com/Nadizin/organizador-de-mp3](https://github.com/Nadizin/organizador-de-mp3)

<p align="right">(<a href="#readme-top">voltar ao topo</a>)</p>

<!-- MARKDOWN LINKS & IMAGES -->
[stars-shield]: https://img.shields.io/github/stars/Nadizin/organizador-de-mp3.svg?style=for-the-badge
[stars-url]: https://github.com/Nadizin/organizador-de-mp3/stargazers
[issues-shield]: https://img.shields.io/github/issues/Nadizin/organizador-de-mp3.svg?style=for-the-badge
[issues-url]: https://github.com/Nadizin/organizador-de-mp3/issues
[rust-shield]: https://img.shields.io/badge/Rust-000000?style=for-the-badge&logo=rust&logoColor=white
[rust-url]: https://www.rust-lang.org/
[egui-shield]: https://img.shields.io/badge/egui%20%2F%20eframe-FF6B35?style=for-the-badge
[egui-url]: https://github.com/emilk/egui
