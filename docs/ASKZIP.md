# Askzip

**Tek cümle:** Dosyalarını küçülten ve hiç açmadan içinde soru sorarak aratan arşiv.
**İngilizce slogan:** *Zip it. Ask it.*

Ad 2026-12-21'de crates.io, npm, PyPI, GitHub kullanıcı adı ve askzip.dev için boş göründü; askzip.com alınmış. Hiçbiri kaydedilmedi. Mengene, içindeki sıkıştırma motorunun adı olarak kalır.

## Kapsam

**0.0.1:** metin dosyaları; `askzip pack klasör`, `askzip ask arşiv "soru"`, `askzip unpack`. Rust kütüphanesi ve CLI, tamamen çevrimdışı, birebir geri açma.

**Sonra:** görsellerde arama, iOS/Android, arşive ekleme, şifreleme.

**Kapsam dışı:** sohbet botu, bulut servisi, video, vektör veritabanı.

## Yeni olan ne?

| İddia | Durum |
|---|---|
| Isıtılmış model: arşiv kendinden 1 MB örnekle modeli eğitir, her 4 KB blok o hazır modelle tek başına açılır | **Ölçüldü**, aşağıda |
| Sıkıştırılmış metin ve anlam indeksi birlikte ham metnin %30'undan küçük | **Sınırda**: 16 KB blokla %29,8, 4 KB blokla %31,1 |
| Anlamca arama ilk 5'te %80 isabet | **Tutmadı**: macOS yerleşik modeliyle %7,2 |
| Aynı küçük model hem sıkıştırır hem arar | **Denenmedi** |

Bağlam karıştırma, sözlük ısıtma ve 1 bitlik vektör ayrı ayrı bilinen fikirler. Yenilik bunların birleşimi; kısa aramada aynısı bulunmadı, kesin literatür taraması yapılmadı. Kanıtlanmadan "devrimsel" ya da "ilk" denmez.

## Deneme 1 (2026-12-21)

Veri: Rust belgeleri, 7,1 MB İngilizce düz metin, 10.449 parça. M5 Max.

### Boyut (yalnız metin, sözlük/örneklem dahil)

| Yöntem | Tek blok açılabilir mi | Oran |
|---|---|---|
| Mengene, tek parça | hayır | %16,0 |
| xz -9e, tek parça | hayır | %20,7 |
| **Mengene ısıtılmış, 4 KB blok** | evet, 3,7 ms | **%21,7** |
| Mengene ısıtılmış, 16 KB blok | evet, 14,5 ms | %20,4 |
| zstd -22 + 1 MB sözlük, 4 KB blok | evet | %25,8 |
| zstd -22 + 112 KB sözlük, 4 KB blok | evet | %30,1 |
| Mengene ısıtmasız, 4 KB blok | evet | %40,7 |

Isıtma arşiv açılırken bir kez 0,9 saniye sürer. Vektör indeksi (512 bit/parça) 669 KB = %9,4; tarama 0,2 ms.

### Arama (400 soru, soru = bölüm başlığı, başlık metinden çıkarılmış)

| Yöntem | İlk 1 | İlk 5 | İlk 10 |
|---|---|---|---|
| macOS NLContextualEmbedding, 1 bit | %2,5 | %7,2 | %10,8 |
| BM25 (kelime) | %29,8 | %55,5 | %65,2 |
| İkisi birlikte | %13,8 | %35,5 | %51,5 |

Yerleşik model arama için eğitilmemiş, sonucu bozuyor. Başlık gerçek bir soru değildir ve başka bölümler de doğru cevap olabilir; yüzdeler yöntemleri kıyaslamak içindir.

## Sıradaki kapı

Arama için eğitilmiş küçük bir modelle (multilingual-e5-small) aynı 400 soruda BM25 açıkça geçilmeli. Geçilmezse ürün "anlamca arama" iddiasıyla çıkmaz.

Sonra: tek model denemesi, Türkçe veri, telefonda ölçüm.

## Yayın sırası (kapı geçilirse)

1. Repo: README'de tek GIF, tek tablo, tekrar üretilebilir ölçüm.
2. Örnekler: Türkçe Vikipedi, kendi notların, kod deposu.
3. Video (30-45 sn): klasör → küçülen dosya → uçak modu → soru → cevap.
4. Tweet: önce video ve tek rakam, altına nasıl çalıştığı, sınırları ve repo.

## Tekrar çalıştırma

`experiments/` içinde sırayla `extract.py` (DOC = Rust html belgeleri), `embed.swift`, `eval.py`; blok ölçümü `cargo run --release --example blocks raw.txt 16 1024`.
