<a id="readme-top"></a>

[![Stargazers][stars-shield]][stars-url]
[![Issues][issues-shield]][issues-url]
[![Rust][rust-shield]][rust-url]

<br />
<div align="center">
  <a href="https://github.com/Nadizin/organizador-de-mp3">
    <img src="assets/icon.png" alt="Logo Organizador de MP3" width="80" height="80">
  </a>

  <h3 align="center">Organizador de MP3</h3>

  <p align="center">
    Sincronize a ordem dos seus arquivos de áudio locais com playlists do YouTube e YouTube Music.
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

O **Organizador de MP3** resolve um problema simples: quando você baixa músicas de uma playlist e joga tudo em uma pasta ou no celular, a ordem original se perde. O programa lê uma playlist pública ou não-listada do YouTube / YouTube Music e ajusta a **data de modificação** de cada arquivo local para bater com a sequência da playlist.

Ao ordenar a pasta ou o player por **Data de modificação (mais recente primeiro)**, todas as faixas aparecem exatamente na mesma ordem.

O que ele faz na prática:
- Aceita links completos (`youtube.com/playlist?list=...`, `music.youtube.com/playlist?list=...`) ou apenas o ID da playlist, mesmo com mais de 100 faixas.
- Limpa acentos, números de faixa (`01 - `), IDs do YouTube (`[xxxxxxxxxxx]`) e tags como `(Official Video)` ou `(Lyrics)` antes de comparar os nomes, fazendo pareamento 1-para-1 para nenhuma música duplicar escolha.
- Tem barra de sensibilidade (`0.40` a `0.90`), espaçamento configurável (`Dias`, `Horas` ou `Segundos (5s)`) e opção de inverter a ordem.
- No desktop, usa um motor nativo em Rust e mantém uma cópia local do `yt-dlp` como fallback automático caso o YouTube mude o layout.

Formatos aceitos: `.mp3`, `.m4a`, `.flac`, `.ogg`, `.opus`, `.wav`, `.aac` e `.wma`.

<p align="right">(<a href="#readme-top">voltar ao topo</a>)</p>

### Feito Com

* [![Rust][rust-shield]][rust-url]
* [![egui][egui-shield]][egui-url]

<p align="right">(<a href="#readme-top">voltar ao topo</a>)</p>

## Começando

### Pré-requisitos

Para usar os binários prontos, não precisa instalar nada. Se quiser compilar do zero:
- Rust (toolchain estável) e Cargo.

### Instalação

**Opção 1 — Baixar pronto (recomendado):**

Acesse [Releases](https://github.com/Nadizin/organizador-de-mp3/releases) e baixe o arquivo do seu sistema:
- Windows: `OrganizadorMP3.exe` (portátil)
- Linux: `OrganizadorMP3-x86_64.AppImage`
- Android: `OrganizadorMP3.apk`

**Opção 2 — Compilar pelo código-fonte:**
```bash
git clone https://github.com/Nadizin/organizador-de-mp3.git
cd organizador-de-mp3
cargo run --release
```

<p align="right">(<a href="#readme-top">voltar ao topo</a>)</p>

## Uso

1. Cole o link ou ID da playlist do YouTube / YouTube Music.
2. Selecione a pasta com suas músicas.
3. Clique em **1. Analisar Playlist & Pasta** para conferir o pareamento e o nível de confiança.
4. Ajuste a **Sensibilidade** se precisar e clique em **2. Sincronizar Datas**.

<p align="right">(<a href="#readme-top">voltar ao topo</a>)</p>

## Estrutura do Projeto

```text
├── src/         # Motor em Rust e interface egui/eframe
├── android/     # Projeto e empacotamento para Android (APK)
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

Daniel (Nadizin) - [GitHub](https://github.com/Nadizin)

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
