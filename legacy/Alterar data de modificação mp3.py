import os
import difflib
from datetime import datetime, timedelta
from unidecode import unidecode

# CONFIGURAÇÕES ---------------------------
pasta_musicas = r'D:\Daniel\Music\Mp3s\Musicas Pessoais\Masturbação de musicas'
pasta_lista = r'D:\Daniel\Desktop\lista'
data_base = datetime.now()  # ⬅️ Agora usa a data e hora atual do sistema
extensoes = ['.mp3', '.m4a', '.flac', '.ogg']
# -----------------------------------------

# Buscar o primeiro arquivo .txt na pasta da lista
arquivo_txt = None
for f in os.listdir(pasta_lista):
    if f.lower().endswith('.txt'):
        arquivo_txt = os.path.join(pasta_lista, f)
        break

if not arquivo_txt or not os.path.isfile(arquivo_txt):
    print(f"❌ Nenhum arquivo .txt encontrado em {pasta_lista}")
    exit(1)

# Função para normalizar nomes
def normalizar(nome):
    return unidecode(nome).lower().replace('-', ' ').replace('_', ' ').strip()

# Lê a lista de músicas do .txt
with open(arquivo_txt, 'r', encoding='utf-8') as f:
    lista_musicas = [linha.strip() for linha in f if linha.strip()]

# Lista de arquivos reais da pasta de músicas
arquivos_na_pasta = [f for f in os.listdir(pasta_musicas)
                     if os.path.splitext(f)[1].lower() in extensoes]

# Mapeia nome normalizado -> nome real
arquivos_normalizados = {normalizar(os.path.splitext(f)[0]): f for f in arquivos_na_pasta}

ajustadas = 0
ignoradas = 0

for i, nome_desejado in enumerate(lista_musicas):
    nome_norm = normalizar(nome_desejado)
    possiveis = difflib.get_close_matches(nome_norm, arquivos_normalizados.keys(), n=1, cutoff=0.6)

    if possiveis:
        nome_arquivo = arquivos_normalizados[possiveis[0]]
        caminho_completo = os.path.join(pasta_musicas, nome_arquivo)

        # Define data de modificação com diferença de dias
        nova_data = data_base - timedelta(days=i)
        timestamp = nova_data.timestamp()

        try:
            os.utime(caminho_completo, (timestamp, timestamp))
            print(f"✓ {nome_desejado} → {nome_arquivo} | {nova_data.strftime('%d/%m/%Y')}")
            ajustadas += 1
        except Exception as e:
            print(f"⚠ Erro ao alterar {nome_arquivo}: {e}")
    else:
        print(f"✗ {nome_desejado} → não encontrado, ignorado")
        ignoradas += 1

# Resumo final
print("\nResumo:")
print(f"Músicas ajustadas: {ajustadas}")
print(f"Músicas ignoradas: {ignoradas}")
