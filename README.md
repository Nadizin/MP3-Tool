# Organizador de MP3

Aplicativo simples e rápido para **sincronizar a ordem dos seus arquivos MP3 locais com playlists do YouTube e YouTube Music**, ajustando a **data de modificação** de cada arquivo na sequência exata da playlist.

Quando você ordena sua pasta ou player de música por **Data de modificação (mais recente primeiro)**, todas as faixas ficam na mesma ordem da playlist original.

---

## Downloads (Windows, Linux e Android)

Acesse a aba **[Releases](../../releases)** para baixar a versão pronta para o seu dispositivo:

- **Windows**: `OrganizadorMP3.exe` (executável único, não precisa instalar nada)
- **Linux**: `OrganizadorMP3-x86_64.AppImage`
- **Android**: `OrganizadorMP3.apk`

---

## Recursos

- **Suporte a YouTube e YouTube Music**: aceita links de playlists públicas ou não-listadas (`youtube.com/playlist?list=...`, `music.youtube.com/playlist?list=...` ou apenas o ID da playlist), inclusive playlists com mais de 100 músicas.
- **Detecção inteligente de padrões**:
  - Remove acentos, números de faixa (`01 - `), IDs do YouTube (`[xxxxxxxxxxx]`) e tags comuns como `(Official Video)`, `(Lyrics)`, `(Audio Oficial)`, etc.
  - Combina título e canal/artista automaticamente e faz correspondência **1-para-1** para evitar que duas músicas escolham o mesmo arquivo.
- **Barra de Sensibilidade (`0.40` a `0.90`)**: ajuste em tempo real o nível de tolerância na comparação dos nomes.
- **Espaçamento configurável**: `Dias (padrão)`, `Horas` ou `Segundos (5s)`, além da opção **Inverter ordem**.
- **Auto-renovação no Desktop (`yt-dlp`)**:
  - O aplicativo usa um motor nativo em Rust (instantâneo) e mantém uma cópia local do `yt-dlp` em `%LOCALAPPDATA%\OrganizadorMP3` (Windows) ou `~/.local/share/OrganizadorMP3` (Linux).
  - Se o YouTube mudar o layout e o motor nativo falhar, o aplicativo **alterna automaticamente para o `yt-dlp`** e **se auto-atualiza** para a versão mais recente do GitHub.
  - Também há o botão **Atualizar Motor** no topo da janela.

---

## Formatos de áudio suportados

`.mp3`, `.m4a`, `.flac`, `.ogg`, `.opus`, `.wav`, `.aac`, `.wma`

---

## Como usar

1. Cole o link da playlist do YouTube ou YouTube Music.
2. Selecione a pasta onde estão suas músicas.
3. Clique em **1. Analisar Playlist & Pasta** para conferir as correspondências e o percentual de confiança.
4. Ajuste a **Sensibilidade** se necessário e clique em **2. Sincronizar Datas**.

> **Android (11 ou superior):** na primeira execução, toque em **Permitir** para conceder acesso aos arquivos (`MANAGE_EXTERNAL_STORAGE`), necessário para que o Android autorize a alteração da data de modificação nos arquivos da pasta de músicas.

---

## Compilando manualmente

### Desktop (Rust)
```bash
cargo build --release
```

### Linux AppImage
```bash
bash scripts/build-appimage.sh
```

### Android APK
```bash
cd android
gradle assembleRelease
```
