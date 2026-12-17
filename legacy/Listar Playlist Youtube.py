import yt_dlp

url = "https://www.youtube.com/playlist?list=PLbj7TtcIOIAS4VsWRiqOcLgRZ4b646c2s"

ydl_opts = {
    'quiet': True,
    'extract_flat': True,
    'skip_download': True,
}

with yt_dlp.YoutubeDL(ydl_opts) as ydl:
    info = ydl.extract_info(url, download=False)
    print(f"Total: {len(info['entries'])} vídeos\n")
    for i, entry in enumerate(info['entries'], 1):
        print(f"{i}. {entry['title']}")
