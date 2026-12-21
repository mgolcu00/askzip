# Mengene

Bağlam karıştırmalı (context mixing) kayıpsız sıkıştırıcı. Hedef: `decompress(compress(x)) == Ok(x)` özelliğini Rattle'da makine koduna kadar ispatlamak. Şu anki kod Rust prototipidir, **henüz hiçbir şey ispatlanmadı**; özellikler yalnızca testlerle denetleniyor.

```sh
cargo build --release
target/release/mengene c girdi cikti.mng
target/release/mengene d cikti.mng girdi
```

`-m` bellek (22 = blok başına yaklaşık 300 MB), `-b` blok boyu (MB), `-t` iş parçacığı. Açarken de sıkıştırırken kullanılan kadar bellek gerekir.

## Nasıl çalışır

1. Model her bit için olasılık tahmin eder: 12 bağlam (son 1-6 bayt, kelime, seyrek ve kayıt/sütun) ve bir eşleşme modeli.
2. Küçük bir sinir ağı (iki katlı karıştırıcı) tahminleri birleştirir, iki APM düzeltir.
3. İkili aritmetik kodlayıcı biti bu olasılıkla yazar. Huffman gibi tam bite yuvarlama yoktur.

Her şey tamsayıdır; kayan nokta olsaydı iki makine farklı tahmin edip veriyi bozabilirdi. Sıkışmayan blok ham saklanır.

## Ölçüm (2026-12-21, bayt)

Rakipler en yüksek seviyede: `zstd --ultra -22`, `brotli -q 11 --lgwin=24`, `xz -9e`. Her dosya açılıp aslıyla karşılaştırıldı.

```
file                raw     zstd22   brotli11       xz9e    mengene
words.txt       2400000     634685     623342     611448     313144
docs.html      12000000      91675      80064      85172      71347
headers.c      12000000    1402632    1368917    1365792    1014541
arm64.bin      12582912    3836412    3485086    3303836    3268531
man.txt         1022906     257142     249485     253228     198906
events.json     3232550     301551     294330     271792     170905
records.bin     4800000    1959734    1325088     844916     341294
TOTAL          48038368    8483831    7426312    6736184    5378668
```

`events.json` ve `records.bin` betikle üretilmiş yapay veridir, `records.bin` kayıt modelini özellikle ödüllendirir. Model ayarları da bu dosyalarla yapıldı; tarafsız sonuç için Silesia gibi ayrı bir küme gerekir.

Hız: M5 Max'te sıkıştırma ve açma blok başına yaklaşık 1,1 MB/s. xz ve zstd çok daha hızlı açar. Mengene arşiv içindir.

## İspat planı

1. **Kodlayıcı:** `lo <= mid < hi` değişmezi ve kodlayıcı/çözücü eşliği. Model yalnızca "deterministik durum makinesi" olarak geçer, iyi tahmin ettiği ispatlanmaz.
2. **Model:** panik yok, sonlanır, olasılık hep 1..=65535.
3. **Kapsayıcı:** başlık ve bloklar; bozuk girdide hata, asla panik değil.
4. **Program:** `main` sözleşmesi ve ikili dosyaya kadar ispat.

CRC ispatın yerine geçmez, diskte ya da ağda bozulan veriyi yakalar.

Rattle yalnızca x86-64 Linux'ta çalışır; araç zincirini kaynaktan kurmak 12 çekirdek ve 32 GB RAM ile 4-6 saat sürer.
