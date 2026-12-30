<h3 align="center"><a href="../../README.md">English</a> &nbsp;|&nbsp; <a href="README.zh-CN.md">简体中文</a> &nbsp;|&nbsp; <a href="README.ru.md">Русский</a> &nbsp;|&nbsp; Türkçe &nbsp;|&nbsp; <a href="README.es.md">Español</a></h3>

> Bu belge, [English README](../../README.md) dosyasının `eb7965c` commit'indeki (sürüm 0.1.4-beta, 2026-12-30) hâlinin çevirisidir. İngilizce README o tarihten bu yana değiştiyse geçerli olan İngilizce sürümdür.

<p align="center">
  <img src="../media/hero-remote.gif" alt="Ony'de Tab Tab ile Windows masaüstü gösteren bir RDP sekmesinden macOS masaüstü gösteren bir VNC sekmesine, ardından bir sorgunun yazılıp çalıştırıldığı bir SQL sekmesine geçiş ve geri dönüş" width="100%">
</p>

<p align="center">
  <img src="../media/rdp-windows.png" alt="Windows 11 masaüstü gösteren bir RDP sekmesi (temsilî)" width="32%">
  <img src="../media/vnc-ubuntu.png" alt="Ubuntu 24.04 masaüstü gösteren bir VNC sekmesi (temsilî)" width="32%">
  <img src="../media/vnc-macos.png" alt="macOS masaüstü gösteren bir VNC sekmesi (temsilî)" width="32%">
</p>

<p align="center"><sub>Windows'a RDP, Ubuntu'ya ve macOS'e VNC. Uzak ekranlar, Ony'nin sekmelerine
yerleştirilmiş Windows 11, Ubuntu 24.04 ve macOS ekran görüntüleridir (kaynaklar
<a href="../../NOTICE">NOTICE</a> dosyasında).</sub></p>

<p align="center">
  <img src="../media/hero-ssh.png" alt="Ony'de sekmelerde SSH oturumları ve bir sunucuda çalışan htop" width="49%">
  <img src="../media/hero-sql.png" alt="Ony'nin veritabanı sekmesinde bir SQL sorgusu ve sonucu" width="49%">
</p>

# Ony

**Ony, güvenlik öncelikli olarak geliştirilmiş bir uzak bağlantı yöneticisidir.** SSH, SFTP, RDP ve
VNC oturumlarını, SMB dosya paylaşımlarını, SQL veritabanlarını ve web konsollarını tek bir pencerede toplar. Tüm
parolalar, Argon2id ile türetilmiş anahtarlarla şifrelenmiş bir dosyada durur ve her kayıt imzalanır; böylece
dosya sizden habersiz değiştirilirse bu fark edilir.

Ony, [mRemoteNXT](https://github.com/cremenescu/mRemoteNXT)'nin Rust ile baştan yazılmış hâlidir;
odağında güvenlik, yanında da taşınabilirlik, hız ve düşük bellek kullanımı vardır. Arayüzünü
[GPUI](https://www.gpui.rs) (Zed editörünün çatısı) üzerinden GPU ile çizer, terminalini
Alacritty'nin motoruyla çalıştırır ve sistemin kendi web görünümünü kullanır. Electron yoktur, paketle
birlikte gelen bir tarayıcı da yoktur. Ony, mRemoteNXT'nin yaptıklarının ötesinde **SQL veritabanlarına**
(SQL Server, PostgreSQL, MySQL, MariaDB, Oracle ve SQLite) doğrudan bağlanır, **HTTP ve HTTPS
arayüzlerini** bir sekmede açar ve Norton Commander tarzında, SFTP ve **SMB** üzerinden her yöne
kopyalama yapan **iki panelli bir dosya yöneticisi** sunar: sunucular, Windows paylaşımları ve NAS
cihazları ile bu bilgisayar arasında. Parolaları **parola yöneticilerinden** (KeePass, 1Password,
Bitwarden, Passbolt ve Proton Pass) okur, eklenecek sunucuları bulmak için **ağ tarar** ve bir ekibin
bağlantı dosyasını **Git eşitleme** ile güncel tutar.

> **mRemoteNXT ile geriye dönük uyumlu değildir.** Ony bağlantılarını kendi `.ony` biçiminde saklar;
> bu biçimi mRemoteNG ve mRemoteNXT açamaz ve Ony hiçbir zaman `confCons.xml` yazmaz.
> Mevcut mRemoteNG ve mRemoteNXT dosyalarını ise **içe aktarır**: bir `confCons.xml` açtığınızda Ony
> onu yanına bir `.ony` olarak dönüştürür, özgün dosyaya dokunmaz.

**[Ony'yi indirin](https://github.com/Sceptive/Ony/releases/latest)**: tüm kurulum dosyaları, sürüm sayfasında
**Assets** (Varlıklar) altında, her sistem için sağlama toplamlarını içeren bir `.sha256` dosyasıyla birlikte bulunur.

| Sistem | Dosya | Notlar |
|---|---|---|
| macOS | `Ony-<version>-macos-arm64.dmg` | Apple silicon, macOS 26 veya daha yenisi. Sceptive'in Developer ID'siyle imzalanmış, Apple tarafından onaylanmış (notarized) ve kendini güncelliyor. |
| Windows | `Ony-<version>-windows-x64.msi` | x64. Kendini güncelliyor. Henüz kod imzalı değil, bu yüzden Windows kurulum dosyasını çalıştırmadan önce sorar. |
| Linux | `.AppImage`, `.flatpak`, `.deb`, `.rpm` veya `.pkg.tar.zst` | x86_64, imzasız. Güncellemeler paket yöneticisinden, AppImageUpdate'ten veya Flatpak'ten gelir. Her birinin hangi dağıtımlarda denendiği [docs/LINUX_SUPPORT.md](../LINUX_SUPPORT.md) dosyasındadır. |

Ony, sistemin görünümüne uyar; Tokyo Night koyu ya da açık temayla:

<p align="center">
  <img src="../media/light-sql.png" alt="Açık temada SQL sekmesi" width="49%">
  <img src="../media/light-encryption.png" alt="Açık temada Change encryption (şifrelemeyi değiştir) iletişim kutusu" width="49%">
</p>

## İçindekiler

- [Pencere](#pencere)
- [Güvenlik](#güvenlik)
- [Parola yöneticileri](#parola-yöneticileri)
- [Tab Tab: bağlantı değiştirici](#tab-tab-bağlantı-değiştirici)
- [SQL veritabanları](#sql-veritabanları)
- [Ağ tarama](#ağ-tarama)
- [SSH, SFTP ve terminal](#ssh-sftp-ve-terminal)
- [Dosya yöneticisi: iki panelde SFTP ve SMB](#dosya-yöneticisi-iki-panelde-sftp-ve-smb)
- [SMB dosya paylaşımları](#smb-dosya-paylaşımları)
- [Uzak masaüstleri: RDP ve VNC](#uzak-masaüstleri-rdp-ve-vnc)
- [Web arayüzleri: HTTP ve HTTPS](#web-arayüzleri-http-ve-https)
- [Quick Connect](#quick-connect)
- [Bağlantıları düzenleme](#bağlantıları-düzenleme)
- [Ekip çalışma alanları](#ekip-çalışma-alanları)
- [Hız ve bellek](#hız-ve-bellek)
- [Platformlar](#platformlar)
- [Ony'nin diğer uygulamalarla karşılaştırılması](#onynin-diğer-uygulamalarla-karşılaştırılması)
- [mRemoteNG veya mRemoteNXT'den geçiş](#mremoteng-veya-mremotenxtden-geçiş)
- [Bağlantı dosyası](#bağlantı-dosyası)
- [Derleme ve test](#derleme-ve-test)
- [Lisans](#lisans)
- [Sceptive hakkında](#sceptive-hakkında)

## Pencere

Her bağlantı dosyası için bir pencere: solda bir ağaç içinde bağlantılar, sağda onların sekmeleri
ve üstte boydan boya tek bir araç çubuğu.

- **New connection** (yeni bağlantı); yanındaki okla bir klasör ya da belirli bir protokol seçilir.
- **Ağacın düğmeleri:** yeni klasör, kaydet, tümünü genişlet ve daralt, sırala ve seçili
  bağlantıyı düzenle.
- **Sync** (eşitle), Save'den sonra; dosya uzak deposu olan bir Git çalışma kopyasındaysa görünür,
  yanındaki okla ne sıklıkta eşitleneceği seçilir (bkz. [Git eşitleme](#git-eşitleme)).
- **Klasörler kapalı başlar**, dosya açıldığında. *Settings › Appearance › Open folders as the file marks
  them* ayarı bunun yerine mRemoteNG'nin açık olarak kaydettiği klasörleri açar.
- **Quick Connect** (hızlı bağlan), tek bir alan: bağlanılacak bir adres ya da taranacak bir ağ. Return
  tuşu geri kalanını bir iletişim kutusunda sorar (bkz. [Quick Connect](#quick-connect)); ok daha önce
  kullanılan adresleri listeler, imleci alanın üzerine getirmek de alanın neleri kabul ettiğini özetler.
- **Sağda:** dosyanın adı ve klasörü, bir yerel kabuk, Settings (ayarlar) ve menü.

Durum çubuğu etkin sekmenin bağlantısını, protokolünü ve adresini gösterir; dosyada kaydedilmemiş
değişiklikler olduğunda ya da dosya salt okunur olduğunda bunu belirtir.

## Güvenlik

Ony, bağlantı dosyasını gerçekte ne ise öyle ele alır: erişebildiğiniz her makinenin ve onların
parolalarının listesi. Aşağıdakilerin çoğu **Settings › Security** sayfasında ayarlanır; dosyanın nasıl
şifrelendiği ve imzalandığı [docs/ONY_FORMAT.md](../ONY_FORMAT.md) dosyasında, henüz yapılacak olanlar ise
[docs/ONY_SEC_PLAN.md](../ONY_SEC_PLAN.md) dosyasında anlatılır.

<p align="center">
  <img src="../media/encryption.png" alt="Change encryption: AES-256-GCM veya ChaCha20-Poly1305, Argon2id veya PBKDF2-SHA1, yalnızca parolalar ya da dosyanın tamamı" width="49%">
  <img src="../media/tampered.png" alt="Ony dışında değiştirilmiş bir dosya salt okunur açılır" width="49%">
</p>

- **Her dosyada bir ana parola.** Yeni bir dosya, yalnızca bir kez gösterilen, rastgele 24 karakterlik
  bir ana parola alır. mRemoteNG'nin herkesçe bilinen yerleşik parolası (`mR3m`) reddedilir; bu parolayla
  içe aktarılmış bir dosya, siz ona kendine ait bir parola verene kadar salt okunur açılır.
- **Argon2id ile anahtar türetme.** Ana parola, 64 MiB bellekle Argon2id üzerinden dosya anahtarına
  dönüşür; böylece çalınmış bir dosya üzerindeki her tahmin, başta ekran kartlarında olmak üzere,
  zamanın yanında bellek de harcatır. Gerektiren dosyalar için PBKDF2-SHA1 kullanılmaya devam edebilir.
- **AES-256-GCM veya ChaCha20-Poly1305.** Saklanan her parola, kimlik doğrulamalı bir şifreyle mühürlenir.
  *File › Change encryption…* bir dosyayı şifreler ve anahtar türetme yöntemleri arasında taşır, her değeri
  yeniden mühürler ve dosyanın tamamını da şifreleyebilir: yalnızca parolaları değil, adları, sunucuları,
  kullanıcı adlarını ve klasörleri de.
- **Kurcalama tespiti.** Her kayıt, dosya anahtarıyla bir HMAC-SHA256 ile imzalanır. Ana parolayı
  bilmeyen biri dosyayı düzenlerse, örneğin bir bağlantıyı başka bir makineye yönlendirmek için, Ony
  dosyayı salt okunur açar, bunu söyler ve sizin kontrol edip kabul etmenizi bekler. İmzanın
  kaldırılması da fark edilir. Dosyanın zamanında imzalanmış eski bir kopyasını geri koymak ise fark
  edilmez: imza onu gerçeğinden ayırt edemez.
- **Kilitleme.** Açık bir dosya, bir süre giriş yapılmadığında (1, 5, 15, 30 veya 60 dakika ya da
  hiçbir zaman; varsayılan 15), ekran kilitlendiğinde veya Mac uyuduğunda ya da *File › Lock*
  (⌃⌘L) ile hemen kilitlenir. Kilitleme ana parolayı ve anahtarları unutur. Açık oturumlar, kilidi
  açana kadar bir kilit ekranının arkasında çalışmaya devam eder; birini yeniden bağlamak önce ana
  parolayı sorar.
- **Touch ID.** Ana parola Keychain'de tutuluyorsa Ony onu yalnızca Touch ID, bir Apple Watch ya da
  Mac'inizin parolasından sonra okur. Bu, Ony'nin kendi denetimidir: başka bir program yine de
  Keychain'den öğeyi isteyebilir; bu durumda Keychain size sorar.
- **Panodaki parolalar.** Kopyalanan bir parola gizli olarak işaretlenir; böylece pano yöneticileri onu
  atlar ve parola bu Mac'te kalır. Bu arada başka bir şey kopyalamadıysanız 30 saniye sonra (10 ile 120
  arası ya da hiçbir zaman) temizlenir. Parolalar ve anahtarlar kullanıldıktan sonra bellekten silinir.
- **SSH sunucu anahtarları.** Bir makineye ilk kez bağlandığınızda Ony anahtarının parmak izini gösterir
  ve ona güvenmeden önce sorar. Değişmiş bir anahtar reddedilir ve nedeni açıklanır; Ony eski anahtarı
  unutup yeniden bağlanmayı önerir.
- **Veritabanı sertifikaları.** Bir PostgreSQL bağlantısı sunucunun sertifikasına güvendiğinde Ony
  gördüğü ilk sertifikayı hatırlar ve başka hiçbirini kabul etmez. SQL Server ve MySQL/MariaDB
  sürücüleri sertifikayı Ony'ye göstermez; bu yüzden orada "güven" seçeneği her sertifikayı kabul eder.
  Oracle'ın sürücüsü sertifikayı ve sunucu adını her zaman denetler; bu yüzden Oracle'da "güven" ayarı
  yoktur.
- **Ekran yakalamadan gizleme.** Ekranda bir parola bulunabildiği sürece (yeni bir ana parola, bağlantı
  düzenleyicisi, ssh'nin sorduğu bir soru) Ony'nin pencereleri macOS'te ve Windows'ta ekran
  görüntülerinin ve ekran paylaşımının dışında tutulur; bunu her zaman ya da hiçbir zaman olacak şekilde
  de ayarlayabilirsiniz. macOS 15 ve sonrasında ScreenCaptureKit üzerine kurulu ekran paylaşım
  araçları bu pencereleri yine de yakalayabilir.
- **Sistemin gizli bilgi deposu.** Ana parolalar ve anahtar parolaları Keychain'de, Windows Credential
  Manager'da veya Secret Service'te tutulabilir. macOS'te bu, siz açana kadar kapalıdır.

**Kötü niyetli sunuculara ve paylaşılan dosyalara karşı.** Bağlandığınız bir makine ya da birinin size
verdiği bir bağlantı dosyası, kendisi için ayrılmış tek paroladan fazlasını alamamalıdır:

- **SSH yalnızca ssh'nin kendi sorularını yanıtlar.** Bir sunucu oturum açma sırasında, istediği
  sözcüklerle kendi sorularını sorabilir; "Enter passphrase for key '~/.ssh/id_ed25519'" ya da başka bir
  makinenin parola istemi bile olabilir. ssh bu soruları soran makinenin adıyla etiketler; Ony de bir
  sunucunun sorusunu dosyadaki yalnızca o makinenin kendi parolasıyla yanıtlar, başka hiçbir şeyle
  değil: asla bir anahtarın parolasıyla ve asla bir atlama sunucusunun ya da onun arkasındaki makinenin
  parolasıyla değil. Bu soruları etiketlemeyen, OpenSSH 8.4'ten eski bir ssh ile Ony saklanan anahtar
  parolalarını kendine saklar ve saklanan bir parolayla yalnızca atlama sunucusu yoksa yanıt verir.
- **Harici araçlar bir bağlantının değerlerini asla çalıştırmaz.** Bir aracın `%Host%`, `%Name%` ve diğer
  makroları, komut satırına çevresindeki tırnaklara uygun yazılmış ortam değişkenleri (`ONY_HOST`,
  `ONY_NAME`, …) olarak ulaşır. Tırnakların dışına çıkmak üzere hazırlanmış bir sunucu ya da ad, örneğin
  `echo '%Name%'` içindeki `'; rm -rf ~ #`, şablon makrolarını tırnak içine alsa da almasa da metin
  olarak ulaşır ve asla çalıştırılmaz.
- **VNC, hesabı doğrulanmamış şifrelemeye vermez.** VeNCrypt'in TLSPlain yöntemi kullanıcı adını ve
  parolayı, yanıt verenin kim olduğu hakkında hiçbir şey kanıtlamayan bir TLS içinde gönderir; bu
  yüzden aradaki herhangi biri onları alabilir. Ony, bağlantı bir SSH atlama sunucusu üzerinden
  geçmedikçe bunu reddeder ve nedenini söyler. Sertifikası (X509) olan bir sunucu, bir tünel üzerinden
  de olsa kendi adına göre denetlenir.
- **Parolalar bir parola yöneticisinde kalabilir.** Bir bağlantı parolasını ve kullanıcı adını dosya
  yerine KeePass, 1Password, Bitwarden, Passbolt veya Proton Pass'ten okuyabilir ve bağlantı başladıktan
  sonra onları bırakır (bkz. [Parola yöneticileri](#parola-yöneticileri)).
- **Kopyalanan parolalar bu Mac'te kalır.** Panoda, Ony ya da 1Password gibi bir parola yöneticisi
  tarafından parola olarak işaretlenmiş içerik RDP ve VNC oturumlarına sunulmaz. Bir pencere
  kilitliyken o penceredeki RDP oturumlarına panodan hiçbir şey sunulmaz.

<p align="center">
  <img src="../media/hostkey.png" alt="Ony, bir makinenin ilk SSH sunucu anahtarına güvenmeden önce sorar" width="49%">
  <img src="../media/security.png" alt="Settings, Security sayfası" width="40%">
</p>

## Parola yöneticileri

Bir bağlantı parolasını dosya yerine bir parola yöneticisinden alabilir; kendine ait bir kullanıcı adı
yoksa kullanıcı adını da. Bu bilgi bağlantı açılırken okunur ve bağlantı başladıktan sonra bırakılır;
dosya yalnızca hangi kaydın okunacağını tutar.

| Yönetici | Ony onu nasıl okur | Neyin kurulması gerekir |
|---|---|---|
| <img src="https://cdn.simpleicons.org/keepassxc" alt="KeePassXC" width="40" height="40"><br>**KeePass** (`.kdbx`, KeePassXC, KeePass ve Strongbox'ın sakladığı şekliyle) | Veritabanını kendisi, salt okunur açar; hiçbir şeyin çalışıyor olması gerekmez | Hiçbir şey |
| <img src="https://cdn.simpleicons.org/1password" alt="1Password" width="40" height="40"><br>**1Password** | 1Password'ün komut satırı aracı `op` üzerinden; 1Password, Ony'ye izin vermek için Touch ID ister | `brew install 1password-cli`, ardından 1Password uygulamasında Settings › Developer › Integrate with 1Password CLI |
| <img src="https://cdn.simpleicons.org/bitwarden" alt="Bitwarden" width="40" height="40"><br>**Bitwarden** (bitwarden.com, bitwarden.eu, kendi sunucunuz, Vaultwarden) | Hesabın kişisel API anahtarıyla oturum açar ve kasayı, Bitwarden'ın uygulamalarının yaptığı gibi ana parolayla kendisi çözer; kuruluş öğeleri de dahil | Hiçbir şey |
| <img src="https://cdn.simpleicons.org/passbolt" alt="Passbolt" width="40" height="40"><br>**Passbolt** (4 ve 5) | Sunucunuzda OpenPGP anahtarınızla (Passbolt'un size indirttiği kurtarma kiti) oturum açar ve Passbolt'un eklentisinin yaptığı gibi onun parolasıyla çözer; kişisel ve paylaşılan kaynaklar | Hiçbir şey |
| <img src="https://cdn.simpleicons.org/proton" alt="Proton" width="40" height="40"><br>**Proton Pass** | Proton'un komut satırı aracı pass-cli üzerinden, çünkü Proton'da oturum açma işlemi başka bir program tarafından doğrudan yapılamaz | `brew install proton-pass-cli`, ardından bir kez `pass-cli login` |

**Kullanımı**

1. **Hesabı ayarlayın, her dosya için bir kez** (KeePass, Bitwarden ve Passbolt): *File › Password
   Managers*, ardından veritabanı ve ana parolası ya da hesap ve oturum açma yöntemi.
   Dosya bunları kendi anahtarıyla mühürlenmiş olarak saklar. 1Password ve Proton Pass, Ony'de ayar
   gerektirmez: kendi araçlarında oturum açın; Ony onlara ait hiçbir şeyi dosyada tutmaz.
2. **Bir bağlantı için kaydı seçin:** düzenleyicide *Credentials › Password from* altında yöneticiyi,
   ardından *Choose…* seçeneğini seçin. Liste aranabilir ve bağlantının sunucusuna ya da adına uyan
   kayıtlarla başlar; bu yüzden kayıtların eşleşen bir URL'ye sahip olması gerekmez.
3. **Ya da Quick Connect'te:** oturum açma adımında *Password from*, Connect ve Save and Connect için
   bir kaydı aynı şekilde seçer.
4. **Bağlanın.** Parola ve bağlantının kullanıcı adı yoksa kullanıcı adı kayıttan gelir. Yönetici
   okunamazsa Ony nedenini söyler ve yeniden denemeyi ya da parola olmadan bağlanmayı önerir.

1Password başvuruları mRemoteNG'nin yazdığı şekilde yazılır; böylece aynı dosya ikisinde de çalışır.
Yukarıdaki logolar sahiplerinin ticari markalarıdır ve Ony'nin birlikte çalıştığı yöneticileri adlandırmak
için gösterilmiştir ([Simple Icons](https://simpleicons.org)); Ony bunların hiçbiriyle bağlantılı değildir.

## Tab Tab: bağlantı değiştirici

<p align="center">
  <img src="../media/switcher.gif" alt="Tab Tab: yazarak süzme, açmak için Enter" width="85%">
</p>

Herhangi bir yerde, bir terminalin ya da uzak masaüstünün içinde bile **Tab tuşuna hızlıca iki kez**
basın; açık her sekme ve dosyadaki her bağlantı bir kart olarak görünür.

- **Yazarak süzün.** Tüm sözcükler ad, sunucu, kullanıcı, port, protokol ve klasörler genelinde
  eşleşmelidir. Yazdığınızla başlayan adlar önce gelir ve eşleşme vurgulanır.
- **Enter** sekmeye gider ya da bağlantı henüz açık değilse onu açar.
- **Alt-Tab gibi.** Değiştirici daha önce kullandığınız sekmede açılır; böylece Tab Tab Enter iki
  oturum arasında gidip gelir.
- **Gezinme.** Oklar kartlar arasında dolaşır; Tab ve Shift-Tab da öyle; Esc kapatır.
- **Ayarlar.** İki yerine üç Tab ile açılacak şekilde ayarlanabilir ya da kapatılabilir.

Oturumların içinde çalışan diğer tuşlar: **Ctrl-W** bir terminalde bile sekmeyi kapatır;
**Ctrl-R** sona ermiş bir oturumu yeniden bağlar ve yazdıklarınıza birkaç saniye yanıt vermemiş bir
terminali (kopmuş bir ağ, takılmış bir sunucu) yeniden bağlamayı önerir; terminal yanıt verdiği sürece
Ctrl-R terminale aittir (bir kabuğun geçmiş araması). İkisi de Settings'te değiştirilebilir.

## SQL veritabanları

<p align="center">
  <img src="../media/sql-editor.gif" alt="Bir sorgunun yazılıp Cmd-Enter ile çalıştırılması" width="85%">
</p>

Bir veritabanı bağlantısı kendine ait bir sekmede açılır; başka bir istemci kurmak gerekmez.

- **Motorlar.**
  - SQL Server (tiberius).
  - PostgreSQL (tokio-postgres).
  - MySQL ve MariaDB (`mysql` crate'i).
  - Oracle (saf Rust ince sürücü, Oracle istemcisi gerekmez; beta).
  - SQLite (yerleşik).
- **SQL Server adlandırılmış örnekleri.** Düzenleyicinin *Instance* alanını doldurun (ya da Quick Connect'e
  `server\INSTANCE` yazın); Ony örneğin portunu sunucunun SQL Server Browser hizmetine (UDP 1434) sorar.
  Port 1433 olarak ya da boş bırakılmışsa Browser'a sorulur; başka bir port olduğu gibi kullanılır. Bir
  atlama sunucusu üzerinden bağlanırken örneğin portunu verin, çünkü bir SSH tüneli Browser'ın UDP
  trafiğini taşıyamaz.
- **TLS.** Zorunlu, tercih edilen ya da kapalı; gerektiğinde "sunucunun sertifikasına güven" seçeneğiyle
  ve sertifika yukarıda anlatıldığı gibi sabitlenerek.
- **Atlama sunucuları üzerinden.** Atlama sunucusu olan bir bağlantı, sunucusuna Ony'nin sizin için
  kurup kapattığı bir SSH tüneliyle ulaşır.
- **Düzenleyici.**
  - Her bağlantı için birden çok sorgu sekmesi; SQL sözdizimi vurgulama ve satır numaralarıyla.
  - `.sql` dosyalarını açma ve kaydetme.
  - Sorgularınız bağlantıyla birlikte saklanır; böylece bir dahaki sefere oradadır.
  - Yazarken veritabanı, şema, tablo ve sütun adlarının tamamlanması. Bir noktadan sonra, önündeki adın
    içinde ne olduğunu listeler: `shop.` için `shop` tablolarını, `o.` için de `FROM orders o`
    ifadesinin `o` dediği tablonun sütunlarını.
- **Çalıştırma.**
  - **⌘↩** (veya Shift-↩) seçimi, hiçbir şey seçili değilse de sekmenin tamamını çalıştırır; **Esc**
    durdurur.
  - SQL Server toplu işleri `GO` noktalarında, Oracle betikleri de SQL\*Plus'ın yaptığı gibi bölünür.
  - Satırlar geldikçe tabloya akar. Birden çok sonuç döndüren bir deyim, her biri için süresi ve satır
    sayısıyla birlikte bir sonuç sekmesi alır.
- **Kopyalama ve dışa aktarma.** İmlecin altındaki değeri, satırı ya da sütun adlarıyla birlikte tüm
  satırları kopyalamak için bir satıra sağ tıklayın; bunlar bir elektronik tabloya sütunlar hâlinde
  yapışan, sekmeyle ayrılmış metin olarak kopyalanır. *Export to CSV…* sonucu bir dosyaya yazar.
- **Şema tarayıcı.** Veritabanları, şemalar, tablolar ve görünümler siz açtıkça yüklenir; bir tablonun
  ilk satırlarını görmek için üzerine çift tıklayın.
- **Salt okunur bağlantılar.** Ony SQL'i çalıştırmadan önce okur ve açıkça bir sorgu olmayan her şeyden
  önce sorar. PostgreSQL, MySQL, MariaDB, Oracle ve SQLite oturumları ayrıca sunucu tarafında da salt
  okunur açılır.

## Ağ tarama

<p align="center">
  <img src="../media/scan.gif" alt="Quick Connect'e bir ağ yazılması, iletişim kutusunda SSH2'nin seçilmesi, beş sunucunun bulunup bir klasöre eklenmesi" width="85%">
</p>

Quick Connect'e bir sunucu yerine bir ağ yazın ve Return'e basın. Ony hangi protokolün aranacağını
sorar, ardından ilerleme çubuklu bir iletişim kutusunda tarama yapar, yanıt verenleri bulur ve
dosyanıza ekler.

- **Aralıklar.** Bir CIDR bloğu (`10.0.0.0/24`), kısa bir aralık (`10.0.0.5-20`) ya da tam bir aralık
  (`10.0.0.5-10.0.1.9`); isteğe bağlı olarak `:port` ile. IPv4, en fazla 4.096 adres.
- **Port.** Yazdığınız port ya da seçilen protokolün standart portu
  (RDP 3389, SSH 22, VNC 5900, HTTP 80, HTTPS 443, SQL Server 1433, PostgreSQL 5432,
  Oracle 1521, MySQL 3306, SMB 445).
- **Nazik.** Her adrese, hemen kapatılan sade bir TCP bağlantısı açılır. Hiçbir şey gönderilmez, hiçbir
  kimlik bilgisi denenmez ve hiçbir yetki gerekmez.
- **Sonuçlar.**
  - Yanıt veren her adres, tarama sürerken hemen bir bağlantı olur; aralığın adını taşıyan, listenin
    en üstünde ve açık duran yeni bir klasörde.
  - Bağlantılar ters DNS'ten adlandırılır. Ters DNS kaydı olmayan RDP sunucuları, herhangi bir oturum
    açmadan önce okunan sertifikalarındaki bilgisayar adıyla adlandırılır.
  - Stop ya da Escape taramayı erken bitirir ve bulunanları tutar. İletişim kutusu ardından kaçının
    yanıt verdiğini ve hangi klasörde olduklarını söyler.
  - Tarama, değiştirilebilen bir dosya gerektirir; iletişim kutusu bunu tarama başlamadan söyler.
- **Hız.** Bir seferde 3 saniyelik zaman aşımıyla on altı adres denenir; böylece bir /24 birkaç saniye
  sürer. İkisi de **Settings › Advanced** sayfasında ayarlanabilir.

## SSH, SFTP ve terminal

- **OpenSSH.** Ony sistemin kendi OpenSSH'sini çalıştırır; böylece `~/.ssh/config` dosyanız, ajanınız
  ve anahtarlarınız bir terminalde çalıştıkları gibi çalışır.
- **Oturum açma.** Bağlantı başına: otomatik, bir anahtar dosyası ya da ajan. Parolalar, Ony'nin askpass
  aracısı üzerinden dosyadan, soran makineyle eşleştirilerek yanıtlanır. Anahtar parolaları sistemin gizli
  bilgi deposunda hatırlanabilir.
- **Atlama sunucuları.** Herhangi bir bağlantı başkaları üzerinden zincirlenebilir; RDP, VNC ve
  veritabanı bağlantıları da aynı zinciri bir tünel üzerinden kullanır.
- **SFTP.** İki panelli bir dosya yöneticisi; her panel bu bilgisayar, dosyadaki herhangi bir SSH
  bağlantısı ya da bir SMB paylaşımı olabilir: bkz. [Dosya yöneticisi: iki panelde SFTP ve SMB](#dosya-yöneticisi-iki-panelde-sftp-ve-smb).
- **Terminal.** Alacritty'nin motoru; şunlarla:
  - sözcük ve satır bazında seçim, seçince kopyalama, köşeli parantezli yapıştırma (bracketed paste)
    ve Copy ile Paste içeren bir sağ tık menüsü;
  - iç içe sekmeler ve bölünmüş paneller (bkz. [Terminal sekmeleri ve bölmeler](#terminal-sekmeleri-ve-bölmeler));
  - fare bildirimi ve IME;
  - 10.000 satırlık geri kaydırma ve yakınlaştırma;
  - altı renk teması;
  - metin göründükçe ses efektleri ve üretilen arka plan müziği; ikisi de açılana kadar kapalı
    (bkz. [Terminal sesi](#terminal-sesi)).
- **SSH anahtarları.** Ony ed25519 anahtarları üretir (parolalar asla bir komut satırına ulaşmaz) ve
  açık anahtarları sizin için kopyalar.
- **SSH yapılandırmasını içe aktarma.** *File › Import SSH Configuration*, `~/.ssh/config` dosyasını
  (`Include`'larıyla birlikte) bağlantılara dönüştürür. Anahtarlar da gelir ve `ProxyJump` bir atlama
  sunucusu zincirine dönüşür.

### Terminal sekmeleri ve bölmeler

<p align="center">
  <img src="../media/terminal-split.gif" alt="Bir kabuk sekmesinin önce sağa, sonra aşağı bölünmesi, ardından ikinci bir iç içe sekme eklenmesi" width="85%">
</p>

Bir terminal sekmesi (yerel kabuk, SSH bağlantısı ya da harici araç) birden fazla terminal
barındırabilir:

- **New Terminal Tab**, ikinci bir sekme satırında, onun altına iç içe bir sekme ekler. Bu satır iki
  sekme olduğunda görünür ve bir tane daha eklemek için **+** içerir.
- **Split Left, Right, Up ve Down**, klavyenin bağlı olduğu terminalin yarısını o tarafta yeni bir
  terminale verir. Bir bölme herhangi bir yönde yeniden bölünebilir.
- **Her yeni terminal kendine ait bir oturumdur;** sekmenin çalıştırdığı şeyi çalıştırır: başka bir
  kabuk ya da aynı bağlantıya, parolası veya parola yöneticisi yeniden okunarak açılan başka bir oturum.
  ssh bir şey sorduğunda soru bağlantının adını verir ve soran panel öne gelir. Cancel yalnızca o paneli
  sonlandırır.
- **Bir ayırıcıyı sürükleyerek** boyutlandırın; alanı yeniden eşit paylaştırmak için ona çift tıklayın.
  Klavyeyi bir panele vermek için ona tıklayın ya da klavyeyle paneller arasında geçin; panelin
  çevresi vurgulanır.
- **Kapatma.** Close Tab kısayolu önce klavyenin bağlı olduğu paneli, ardından son paneliyle birlikte
  iç içe sekmeyi, sonra da son terminaliyle birlikte pencerenin sekmesini kapatır. Reconnect yalnızca
  sona eren paneli yeniden başlatır.
- **Geri yükleme.** Yeniden açılan sekmeler iç içe sekmeleri ve bölmeleriyle geri gelir. Bu sürümden
  önceki sürümler onları tek bir terminal olarak yeniden açar.
- Sekme başına en fazla 16 terminal.

| | macOS | Linux ve Windows |
|---|---|---|
| New Terminal Tab | ⌘T | Ctrl+Shift+T |
| Split Right | ⌘D | Ctrl+Shift+D |
| Split Down | ⇧⌘D | Ctrl+Shift+E |
| Split Left, Split Up | yalnızca menüden | yalnızca menüden |
| Soldaki, sağdaki, üstteki, alttaki panele geçme | ⌥⌘ ve oklar | Ctrl+Alt ve oklar |
| Sonraki ve önceki terminal sekmesi | ⌃Tab, ⌃⇧Tab | Ctrl+Alt+PageDown, Ctrl+Alt+PageUp |
| Close Pane | Close Tab kısayolu | Close Tab kısayolu |

Komutlar **View** menüsünde ve terminalin sağ tık menüsünde de bulunur; her kısayol
**Settings › General** sayfasında değiştirilebilir.

<p align="center">
  <img src="../media/terminal-split.png" alt="İki iç içe sekmeli bir kabuk sekmesi: solda bir dağıtım günlüğü, sağ üstte bir sunucu listesi ve sağ altta bir dosya listesi" width="85%">
</p>

### Terminal sesi

Ses temalarıyla terminal deneyimini canlandırabilirsiniz. İki bölüm de
**Settings › Terminal › Sound** sayfasında açılana kadar kapalıdır ve her ses çalınırken Ony tarafından
üretilir: hiçbir ses dosyası yoktur ve ağ üzerinden hiçbir şey gitmez.

<p align="center">
  <a href="../media/terminal-sound.mp4"><img src="../media/terminal-sound.png" alt="Başlangıç satırları ve bir dizin listesi yazdıran bir kabuk sekmesi; önce yalnızca ses efektleriyle, sonra arka plan müziğiyle" width="85%"></a>
</p>
<p align="center"><em>Sesli videoyu izlemek için resme tıklayın. Önce yalnızca efektler: başlangıç satırları
her seferinde bir satır olarak belirir, her biri birkaç tık ve bir bip sesiyle; yazmak ise sessizdir. Ardından arka plan
müziği Focus havasında açılır; aynı satırların ve taşarcasına akıp zil sesiyle biten bir derleme
günlüğünün altında.</em></p>

- **Ses efektleri.** Her karakter göründüğünde bir tık, her yeni satır için bir bip ve zil için bir
  çan sesi. Üç stil: *Chip* (kare dalgalar, varsayılan), *Soft* ve *Typewriter*.
- **Yazdıklarınız değil, programların yazdırdıkları.** Bastığınız tuşlar ses çıkarmaz; onların yankısı,
  yani siz yazarken kabuğun ya da sunucunun geri gösterdiği karakterler de çıkarmaz: yalnızca bir
  programın yazdırdıkları tıkırdar ve yalnızca onun yeni satırları bip sesi çıkarır. Bir saniye içinde
  gelmeyen yankı artık beklenmez.
- **Taşkınlar bile hoş kalır.** Saniyede en fazla 24 tık çalınır; bir program bundan fazlasını
  yazdırırken, örneğin büyük bir dosyanın `cat` çıktısında, tıklar program durana kadar saniyede 8'e
  yavaşlar.
- **Arka plan müziği,** çalınırken üretilir ve üç havası vardır: *Calm*, *Focus* ve *Night*.
  Metin akarken hareketlenir, yarım dakikalık sessizlikten sonra yumuşak bir zemin sesine incelir.
  Her parça bir sayıdan, Settings'te gösterilen **seed** (tohum) değerinden gelir: **New seed** başka
  bir tohum seçer ve müzik hemen değişir; **Play** ekranda bir terminal olmadan orada dinlemenizi sağlar.
  Tohum saklanır; böylece bir dahaki sefere aynı parça çalar.
- **Yalnızca ekrandaki terminal duyulur,** öndeki pencerede (Settings, Ony'nin herhangi bir penceresine
  izin verecek şekilde ayarlanabilir). Arka plandaki sekmeler, kilitli pencereler ve RDP, VNC ve web
  sekmeleri sessizdir; başka türde bir sekme gösterildiğinde müzik yavaşça kısılarak biter.
- **Sessiz bağlantılar.** Bir bağlantı ya da klasör, düzenleyicide *Silent* olarak ayarlanabilir; örneğin
  üretim sunucularının bulunduğu bir klasör. Bir dosya yalnızca sesi kapatabilir: sesi açamaz.
- **Mute** (sessize al) View menüsündedir; macOS'te ⇧⌘M, diğer sistemlerde Ctrl+Shift+Alt+M.

Ses, sistemin varsayılan çıkışından çalınır: CoreAudio, WASAPI ya da Linux'ta ALSA (PulseAudio ve
PipeWire kendi ALSA eklentileri üzerinden). İki ayar da kapalıyken Ony hiçbir ses aygıtı açmaz.

## Dosya yöneticisi: iki panelde SFTP ve SMB

<p align="center">
  <img src="../media/sftp-copy.gif" alt="Dosya yöneticisinde yan yana iki sunucu; F5, 180 MB'lık bir yedeği bu bilgisayar üzerinden web-01'den web-02'ye kopyalar" width="85%">
</p>

Bir SSH bağlantısında *Transfer files (SFTP)*, Norton Commander tarzında bir dosya yöneticisi açar:
yan yana, klavyeyle kullanılan ve bir panelden diğerine kopyalama yapan iki panel. Bağlantı solda, bu
bilgisayar sağdadır ve her panelin başlığı onun ne gösterdiğini değiştirir.

- **Her iki panelde de herhangi bir yer.** Bu bilgisayar, dosyadaki herhangi bir SSH bağlantısı ya da bir SMB paylaşımı
  (bkz. [SMB dosya paylaşımları](#smb-dosya-paylaşımları)); panelin başlığından seçilir (Alt-F1, Alt-F2). Böylece dosyalar yukarı, aşağı, bir sunucunun iki klasörü arasında
  ve **bir sunucudan diğerine** gider.
- **Sunucudan sunucuya, bu bilgisayar üzerinden.** Veri bir sunucudan okunur ve diskine asla değil,
  bu bilgisayarın belleği üzerinden diğerine yazılır; bir seferde yalnızca birkaç megabayt tutulur.
  Sunucuların birbirine ulaşması ya da güvenmesi gerekmez; farklı atlama sunucularının arkasında
  olabilirler ve onlara hiçbir kimlik bilgisi ya da ajan iletilmez. Durum satırı hızla birlikte
  *through this computer* (bu bilgisayar üzerinden) yazar; böylece sürenin uzunluğu sürpriz olmaz. Tek bir
  sunucu içindeki taşıma bir yeniden adlandırmadır ve hiç veri taşımaz.
- **Terminaldekiyle aynı SSH.** Ony sistemin `ssh` programını SFTP alt sistemiyle çalıştırır; böylece
  anahtarlar, ajan, atlama sunucuları, Ony'nin bilinen sunucuları, sunucu anahtarı soruları ve
  saklanan parolalar bir SSH sekmesinde olduğu gibi çalışır. Ayrıca yapılandırılacak bir SSH
  kütüphanesi yoktur.

<p align="center">
  <img src="../media/sftp-conflict.png" alt="index.html dosyasının zaten var olduğunu gören bir kopyalama, iki boyutu ve tarihi göstererek Replace, Skip, Keep both veya Cancel all diye sorar" width="85%">
</p>

**Veri kaybettirmeyen aktarımlar**

- **Yanına yazılır, sonra yeniden adlandırılır.** Bir dosya hedefinin yanına `.<name>.<number>.ony-part`
  olarak yazılır ve tamamlandığında yeniden adlandırılır; böylece yarıda kesilen bir kopyalama asla gerçek
  adın altında yarım bir dosya bırakmaz.
- **Kaldığı yerden sürdürülür.** Yarıda kesilen bir kopyalama, kaynak değişmediyse ve oradakinin gerçekten
  yazılmış olan şey olduğu doğrulandıktan sonra `.ony-part` dosyasından devam eder.
- **Üzerine yazılmaz, sorulur.** Zaten var olan bir ad, panellerin altındaki bir şeritte bir soruya
  dönüşür: Replace, Skip, Keep both veya Cancel all; iki boyut ve tarihle ve *For all like this*
  (bunun gibi tümü için) seçeneğiyle. Bu sırada gezinme devam eder ve sekmenin başlığı beklendiğini
  belirtir.
- **Taşımalar özgün dosyayı korur;** kopya tamamlanıp boyutu eşleşene kadar. İki bağlantı üzerinden
  erişilen tek bir dosya da bir taşıma onu silmeden önce tanınır.
- **Hatalar toplanır.** Başarısız olan bir dosya diğerlerini durdurmaz; hatalar sonunda Try again
  (yeniden dene) ile birlikte listelenir. Zamanlar ve izinler, hedefin desteklediği yerlerde korunur.
- **Sunucudan gelen adlara güvenilmez.** `/` içeren ya da `..` olan bir ad reddedilir; böylece hiçbir
  sunucu bir indirmeyi kendi klasörünün dışına yazdıramaz. Özyinelemeli bir kopyalama ya da silmede
  sembolik bağlantılar asla izlenmez.

**Tuşlar**

| Tuş | İşlevi |
|---|---|
| Ctrl-Left / Ctrl-Right (Mac'te Cmd) | sol / sağ panel |
| Return, Backspace | bir klasörü açma, üst klasörüne gitme |
| Insert veya Space; `+`, `-`, `*` | işaretleyip aşağı inme; desene göre işaretleme veya işareti kaldırma, tersine çevirme |
| harfler | onlarla başlayan ada atlama |
| F5 / F6 (Cmd-5 / Cmd-6) | diğer panele kopyalama / taşıma; F6 tek bir klasör içinde yeniden adlandırır |
| Shift-F6 | yeniden adlandırma |
| F7 / F8 veya Delete | yeni klasör / silme (her zaman, sayısıyla birlikte sorulur) |
| F9 (Cmd-9) | menü: sıralama, gizli dosyalar, bir klasöre gitme, yolu kopyalama, panelleri değiştirme |
| F10 | sekmeyi kapatma |
| Alt-F1 / Alt-F2 | sol / sağ panelin ne gösterdiği |
| Alt-1 … Alt-4, Alt-0 | bir kopyalamanın sorusunu yanıtlama / bunun gibi tümü için |
| Ctrl-R / Ctrl-U (Mac'te Cmd) | klasörü yeniden okuma veya yeniden bağlanma / panelleri değiştirme |

Her şey fareyle de yapılabilir: alttaki çubuk düğmelerden oluşur, satırların bir menüsü vardır ve sütun
başlıkları sıralama yapar. **Sürüklemek** paneller arasında ve Finder'dan bir panele kopyalar; bir
klasörün satırına bırakılan öğe o klasöre gider. Tab anlamını korur: Tab Tab burada da her yerde olduğu
gibi [bağlantı değiştiriciyi](#tab-tab-bağlantı-değiştirici) açar.

Dahil olmayanlar: dosyaları görüntüleme ya da düzenleme, izinleri değiştirme, FTP, SCP ve klasörleri
eşitli tutma.

## SMB dosya paylaşımları

<p align="center">
  <img src="../media/smb-copy.gif" alt="Solda bir NAS'ın Projects paylaşımı, sağda SFTP üzerinden bir sunucu; F5, 46 MB'lık bir sürümü bu bilgisayar üzerinden paylaşımdan sunucuya kopyalar" width="85%">
</p>

Bir **SMB** bağlantısı Windows paylaşımlarını, Samba sunucularını ve NAS cihazlarını aynı iki panelli
[dosya yöneticisinde](#dosya-yöneticisi-iki-panelde-sftp-ve-smb), aynı tuşlarla ve aynı özenli
aktarımlarla açar. Her iki panel de onu bu bilgisayarın, bir SSH sunucusunun ya da başka bir paylaşımın
yanında gösterebilir; böylece bir sürüm, bu bilgisayar üzerinden tek bir F5 ile NAS'tan bir sunucuya
gider.

- **Klasör olarak paylaşımlar.** Bir SMB panelinin en üstü sunucunun paylaşımlarını listeler (gizli `$`
  paylaşımları hariç) ve her biri bir klasör gibi açılır. Bir bağlantı bir paylaşımda ve onun içindeki
  bir klasörde başlayabilir; bu, **List shares…** ile paylaşımların sunucudan istendiği düzenleyicide
  ayarlanır ya da Quick Connect'e yazılır: `smb://nas-01/Projects/2026` veya
  `\\nas-01\Projects`.
- **Şifreli ya da reddedilir.** Ony SMB 2 ve 3 konuşur ve her zaman imzalar. Varsayılan olarak
  **SMB 3 şifrelemesini zorunlu tutar** ve şifreli olmayan bir paylaşımı açmaz; birçok ev tipi NAS
  cihazı da şifreli değildir. *Prefer* yine de açar ve bunu panelin alt bilgisinde *Not encrypted*
  (şifreli değil) diye belirtir; *Off* hiçbir şey istemez.
- **Oturum açma.** Kullanıcı adı, parola ve etki alanı, her bağlantıda olduğu gibi dosyadan ya da bir
  [parola yöneticisinden](#parola-yöneticileri). Dosyada olmayan bir parola sekmede sorulur. Konuk ve
  anonim erişim reddedilir; böylece herkesi içeri alacak bir sunucu, sizi tanıyan bir sunucuyla
  karıştırılmaz.
- **SMB'nin kanıtlamadıkları.** NTLM ile oturum açar; NTLM ise sunucunun kim olduğunu kanıtlamaz: o
  adreste yanıt veren kim olursa olsun, parola için çevrimdışı saldırıya açık bir yanıt alır.
  Düzenleyici bunu belirtir; SMB'yi yalnızca güvendiğiniz sunucular ve ağlarla kullanın.
- **Adlar.** Windows'un tutamadığı adlar, örneğin `a:b` ya da `what?`, macOS'in bunlar için kullandığı
  özel kullanım karakterleriyle gönderilir; bir Mac ve Mac'ler için ayarlanmış bir Samba sunucusu bunları
  özgün hâlleriyle gösterir.
- **Yardımcı program yok.** SMB, Rust'ta [smb2](https://crates.io/crates/smb2) kütüphanesiyle konuşulur;
  hiçbir şey bağlanmaz (mount edilmez) ve `smbclient` ya da bir sistem paylaşımı gerekmez.

<p align="center">
  <img src="../media/smb-panes.png" alt="Sol panelde nas-01'in Projects paylaşımı, sağda SFTP üzerinden web-01'in ana klasörü" width="49%">
  <img src="../media/smb-editor.png" alt="Bir SMB bağlantısında düzenleyici: sunucu, port, paylaşım, klasör, List shares…, Required olarak ayarlanmış Encryption seçici ve NTLM ile ilgili not" width="49%">
</p>

Tarayıcı, SMB sunucularını da diğerleri gibi 445 numaralı portta bulur (bkz.
[Ağ tarama](#ağ-tarama)). Dahil olmayanlar: SMB 1, Kerberos ile oturum açma, başka sunuculara giden DFS
bağlantıları ve bir paylaşımı sisteme bağlama.

## Uzak masaüstleri: RDP ve VNC

- **RDP**, mRemoteNXT'nin kullandığı motor üzerinden FreeRDP 3 ile çalışır.
  - **Görüntü.** Masaüstü panele sığar ve boyutunu izler ya da sabit veya ölçeklenmiştir; Retina
    çözünürlüğünde. Her bağlantı ya da klasör, *RDP display* sayfasında mRemoteNG'nin renk derinliğini
    ve görsel anahtarlarını (önbelleğe alınmış bit eşlemler, yazı tipi yumuşatma, duvar kâğıdı, temalar,
    masaüstü kompozisyonu) ayarlar; bunlar görünümü bant genişliği karşılığında değiş tokuş eder.
    mRemoteNG'nin varsayılanı olan 15 ve 16 bit renk, Settings bunların kullanılmasını söylemedikçe
    32 bitle bağlanır.
  - **Yönlendirme.** *RDP local resources* sayfasında: bu Mac'in sürücü olarak paylaşılan bir klasörü ve
    metni ve resimleri iki yönde taşıyan (kopyalanan parolalar hariç), bağlantı başına kapatılabilen
    pano. Ses, bağlantı başına burada çalar, uzak bilgisayarda kalır (o kendi çıkış aygıtını korur) ya da
    hiç gönderilmez.
  - **Ağ.** RD Gateway ve otomatik yeniden bağlanma.
  - **Sertifikalar.** Sor, katı ya da kabul et; parmak izleri hatırlanır.
  - **Keep remote awake.** Siz uzaktayken oturumun boşta kalıp kapanmasını önler.
- **VNC**, LibVNCClient ile çalışır.
  - **Oturum açma yöntemleri.** VNC parolası, Apple, UltraVNC MS-Logon II ve TLS'li VeNCrypt (TLSPlain
    yalnızca bir SSH atlama sunucusu üzerinden).
  - **Görüntü ve giriş.** Ölçekleme ya da 1:1, yalnızca görüntüleme, pano metni ve Ctrl-Alt-Del.

## Web arayüzleri: HTTP ve HTTPS

Yönlendirici sayfaları, panolar (dashboard) ve cihaz konsolları sistemin kendi web görünümünde
(macOS'te WKWebView, Windows'ta WebView2) bir sekmede açılır; geri, ileri, yeniden yükle ve
"tarayıcıda aç" seçenekleriyle.

- **Oturum açma.** Saklanan kullanıcı adı ve parola HTTP Basic, Digest ve NTLM isteklerini yanıtlar ve
  ilk oturum açma formunu doldurur. Ony formu asla sizin yerinize göndermez ve yalnızca bağlantının
  kendi sunucusunda doldurur.
- **Kendinden imzalı sertifikalar.** Her sunucu için bir kez, parmak izine göre karar verirsiniz;
  sertifika değişirse yeniden sorulur. Bu, bir sayfanın yönlendirildiği sunucu için de geçerlidir;
  örneğin vCenter bir adresi tam adına yönlendirir. Başka yerlerden gelen resimler ve betikler ise
  yalnızca sistemin denetimlerinden geçer.
- **Çerezler.** Bağlantı dosyası başına tutulur; Quick Connect sayfaları hiç çerez tutmaz.

## Quick Connect

Yeniden açılacak sekmesi olmayan bir pencere, klavye Quick Connect'te olacak şekilde başlar; dosyasının
parolası yazıldıktan sonra da öyle. `[protocol://][user@]host[:port]` yazın ve Return'e basın; bunun
yerine bir ağ yazarsanız o ağ taranır (bkz. [Ağ tarama](#ağ-tarama)). İmleci alanın üzerine getirmek
bunu, bağlantı değiştiriciyi açan Tab sayısıyla birlikte özetler.

1. **Protokol.** Ony hangi protokolün kullanılacağını sorar; standart bir portun işaret ettiği
   protokolle (`:5432` PostgreSQL'dir), o adres için daha önce kullanılanla ya da en son kullanılanla
   başlar. Bir şema yazılırsa soru atlanır: `ssh`, `rdp`, `vnc`, `http`, `https`, `mssql`, `postgres`,
   `mysql` (veya `mariadb`), `oracle` ve `smb` (veya `cifs`). Bir yol veritabanını ya da SMB için
   paylaşımı ve klasörü belirtir; `\\nas-01\Projects` gibi bir Windows yolu olduğu hâliyle SMB'dir.
2. **Oturum açma.** O protokolün oturum açmak için kullandığı alanlar: kullanıcı adı ve parola; RDP ve
   SMB için etki alanı, SMB için ayrıca paylaşım; SQL Server, PostgreSQL, Oracle ve MySQL için
   veritabanı; SSH için oturum açma yöntemi (otomatik, parola, anahtar dosyası ya da ajan) ve anahtar
   dosyası.
   **Advanced** portu ve en sık değiştirilen ayarları içerir: RDP için renkler ve pano, VNC için yalnızca görüntüleme, veritabanları için TLS
   ve sunucunun sertifikasına güvenme. **Password from**, parolayı yazmak yerine bir
   [parola yöneticisi](#parola-yöneticileri) kaydından alır.
3. **Connect ya da Save and Connect.** Connect bağlantıyı dosyanızın dışında tutar. Save and Connect onu
   önce, parolası da dahil olmak üzere seçili klasöre koyar ve oradan açar; bunun için değiştirilebilen
   bir dosya gerekir.

Son 20 adres protokolleriyle birlikte hatırlanır. Connect ile yapılmış bir bağlantı sonradan da
saklanabilir: *File › Save Current Tab as Connection…* ya da sekmesine sağ tıklamak, onu seçili klasöre
koyar ve adlandırmanız için düzenleyiciyi açar.

## Bağlantıları düzenleme

- **Her bağlantı dosyası için bir pencere.** Klasörler ayarları ağaç boyunca aşağı aktarır; sekmeler
  paneller hâlinde gruplanabilir.
- **Düzenleme.** Sürükle bırak, çoklu seçim, kopyalama, çoğaltma ve ada ya da adrese göre sıralama.
- **Simgeler ve renkler.** Her bağlantı ya da klasör, 69 tek renkli simgeden birini ve kendine ait bir
  rengi alır; renk paletlerden, hex değerinden ya da kaydırıcılardan, aynı anda birçok satır için
  ayarlanır.
- **Düzenleyici.** Değişiklikler açık sekmelere hemen ulaşır; oturumu etkilenen bir sekme yeniden
  bağlanmayı önerir.
- **Harici araçlar.** `%Host%`, `%Username%`, `%Port%` ve diğer makroları içeren komut satırları; bunların
  değerleri komuta kabuk metni olarak değil, her zaman ortam değişkenleri olarak ulaşır (bkz. Güvenlik).
  Parola asla bir komut satırında değil, ortam üzerinden geçer.
- **Geri yükleme.** Pencereler ve sekmeler bulundukları yere geri gelir; Ony otomatik olarak kaydeder ve
  numaralı yedekler tutar.
- **Diller.** İngilizce, Çekçe, Fransızca, Lehçe, Portekizce (Brezilya), Rumence ve Türkçe.

## Ekip çalışma alanları

Bir ekip bağlantı dosyalarını paylaşıp güncel tutabilir. Git eşitleme bunu yapmanın ilk yoludur ve
çalıştırılacak yeni bir şey gerektirmez; birlikte çalışmanın başka yolları da yolda.

### Git eşitleme

Uzak deposu olan bir Git çalışma kopyasında tutulan bir bağlantı dosyası, araç çubuğunda bir **Sync**
düğmesi alır.

<p align="center">
  <img src="../media/git-sync-menu.png" alt="Araç çubuğundaki Sync düğmesi ve menüsü: Sync now, Sync by hand ya da her 5, 15 veya 30 dakikada bir" width="49%">
  <img src="../media/git-sync-conflict.png" alt="Dosya hem burada hem uzak depoda değiştirilmiş: Ony sizinkini tutmayı ya da onlarınkini almayı sorar" width="49%">
</p>

- **Ne zaman.** Elle ya da düğmenin yanındaki menüden seçilerek her 5, 15 veya 30 dakikada bir. Bu, o
  dosya için bu bilgisayarın tercihidir; dosyanın kendisi değişmez.
- **Bir eşitleme ne yapar.** Kaydeder, yalnızca dosyayı commit eder (çalışma kopyasındaki diğer
  değişiklikler size kalır), pull ve push yapar. Uzak depodan gelen hemen okunur; açık sekmeler ve
  klasörler oldukları gibi kalır.
- **İki taraf da değiştirdiyse.** Ony sorar: sizinkini tutmak ya da onlarınkini almak. Diğer sürüm Git
  geçmişinde kalır. Bir `.ony` dosyası bir bütün olarak imzalandığı için Ony ikisini asla karıştırmaz.
- **Oturum açma.** Kendi `git` programınız ve onun ayarları üzerinden: SSH anahtarları ve ajan, kimlik
  bilgisi yardımcıları. Hiçbir şey terminalde sorulmaz; başarısız bir eşitleme nedenini pencerede söyler.
- **Parolalar.** Herkesin dosyanın ana parolasına ihtiyacı vardır ya da ekip, dosyada saklanan parolalar
  yerine [parola yöneticileri](#parola-yöneticileri) kullanır.
- **Yedekler.** Ony yedeklerini dosyanın yanındaki `backups/` klasöründe tutar: bunu `.gitignore`
  dosyasına ekleyin.

## Hız ve bellek

- **Yerel kod.** Ony, iki C motoru (FreeRDP ve LibVNCClient) dışında yerel Rust'tır. Arayüzü GPUI
  üzerinden GPU tarafından çizilir.
- **Paketle gelen tarayıcı motoru yok.** Web sekmeleri sistemin web görünümünü kullanır.
- **Arayüz iş parçacığının dışında.** Uzak masaüstleri yalnızca en yeni karelerini tutar; böylece yavaş
  bir ağ asla resim kuyruğu oluşturmaz. Her veritabanı oturumu kendine ait bir iş parçacığında çalışır
  ve satırlarını akış hâlinde gönderir.
- **Küçük.** Dört SSH oturumu ve bir veritabanı sekmesi açıkken Ony'nin sürüm derlemesi macOS'te
  yaklaşık 70 MB fiziksel bellek kullanır.

## Platformlar

| | macOS | Linux | Windows |
|---|---|---|---|
| Durum | Birincil: imzalı, onaylanmış (notarized) DMG | Derleniyor ve çalışıyor | Derleniyor ve çalışıyor, test edildi; MSI henüz kod imzalı değil |
| SSH, SFTP, terminal, veritabanları | ✓ | ✓ | ✓ |
| RDP | ✓ | ✓, henüz pano yok | ✓ |
| VNC | ✓ | Test edilmedi | ✓ |
| HTTP/HTTPS | ✓ WKWebView | Henüz yok | ✓ WebView2 |
| SMB dosya paylaşımları | ✓ | Test edilmedi | Test edilmedi |
| Ekip çalışma alanları: Git eşitleme | ✓ | ✓ | ✓ |
| Touch ID, ekran kilidi algılama | ✓ | — | — |
| Güncellemeler | Sparkle | Paket yöneticisi | WinSparkle |

macOS derlemesi Apple silicon üzerinde macOS 26 veya daha yenisini gerektirir. Linux'ta neyin çalıştığı
ve neyin hâlâ eksik olduğu [docs/LINUX_SUPPORT.md](../LINUX_SUPPORT.md) dosyasındadır.

## Ony'nin diğer uygulamalarla karşılaştırılması

Ony'nin kasası, dosyanın tamamını şifreleme ve imzalı kayıtlarla birlikte AES-256-GCM veya
ChaCha20-Poly1305 ile Argon2id'dir; SQL Server, PostgreSQL, MySQL, MariaDB, Oracle ve SQLite açar;
kötü niyetli sunuculara karşı da sunucu anahtarlarını ve sertifikaları sabitler, makroları asla kabuk
metni olarak çalıştırmaz, panoyu ve ekran yakalamalarını gizler ve kendini kilitler.

**Güvenlik**

| Uygulama | Belgelenmiş kasa | Veritabanları | Kötü niyetli sunuculara karşı savunma |
|---|---|---|---|
| **Ony** | **Evet** | **Evet:** 6 motor | **Evet** |
| Remote Desktop Manager | Evet | Hayır | Belirtilmemiş |
| Royal TS / TSX | Kısmen | Hayır | Belirtilmemiş |
| Termius | Evet | Hayır | Belirtilmemiş |
| mRemoteNG | Hayır | Hayır | Belirtilmemiş |
| MobaXterm | Hayır | Hayır | Belirtilmemiş |
| SecureCRT | Hayır | Hayır | Belirtilmemiş |
| XPipe | Evet | Hayır | Belirtilmemiş |
| Electerm | Hayır | Hayır | Belirtilmemiş |
| Remmina | Hayır | Hayır | SSH sunucu anahtarı denetimleri |
| 1Remote | Hayır: parolalar yalnızca gizlenmiş (obfuscated) | Hayır | Belirtilmemiş |
| Tabby | Hayır | Hayır | Belirtilmemiş |
| Apache Guacamole | Sunucu tarafında | Hayır | Belirtilmemiş |
| Teleport | Hiçbir gizli bilgi saklamaz | Evet, bir erişim platformu olarak | Kısa ömürlü sertifikalar |

**Kapsam**

| Uygulama | Sistemler | Protokoller | Lisans | Kurumsal destek | Ekip çalışma alanları |
|---|---|---|---|---|---|
| **Ony** | Win, Mac, Linux | SSH, SFTP, SMB, RDP, VNC, SQL, HTTP | GPL-2.0-or-later | **Evet** (Sceptive) | **Evet:** kendi Git'iniz üzerinden Git eşitleme |
| Remote Desktop Manager | Win, Mac, Linux, Telefon | RDP, SSH, VNC, HTTP, SFTP, K8s | Kapalı | Evet (Devolutions) | Ücretli: Devolutions Server, Hub veya SQL Server |
| Royal TS / TSX | Win, Mac, Telefon | RDP, SSH, Telnet, VNC, HTTP, SFTP | Kapalı | Evet (Royal Apps) | Birleştirilen paylaşılmış bir dosya ya da Royal Server |
| Termius | Win, Mac, Linux, Telefon | SSH, SFTP, Telnet | Kapalı | Evet (Termius Corporation) | Ücretli: Termius'un bulutunda ekip kasaları |
| mRemoteNG | Win | RDP, VNC, SSH, Telnet, HTTP | GPL-2.0 | Hayır (topluluk) | Paylaşılan bir SQL veritabanı, beta aşamasında |
| MobaXterm | Win | SSH, SFTP, Telnet, RDP, VNC | Kapalı | Evet (Mobatek) | Paylaşılan bir oturum dosyası |
| SecureCRT | Win, Mac, Linux | SSH, Telnet, SFTP, RDP | Kapalı | Evet (VanDyke Software) | Yerleşik değil: paylaşılan bir yapılandırma klasörü |
| XPipe | Win, Mac, Linux | SSH, RDP, VNC, K8s | Açık çekirdek, Apache-2.0 | Evet (XPipe UG) | Ücretli: kendi Git'inizde ekip kasaları |
| Electerm | Win, Mac, Linux, Telefon, Web | SSH, SFTP, Telnet, RDP, VNC, HTTP | MIT | Hayır (topluluk) | Hayır: tek kişi için eşitleme |
| Remmina | Linux | RDP, VNC, SSH, SFTP, HTTP | GPL-2.0-or-later | Hayır (topluluk) | Hayır |
| 1Remote | Win | RDP, SSH, VNC, Telnet, SFTP | GPL-3.0 | Hayır (topluluk) | Paylaşılan bir MySQL veya PostgreSQL veritabanı |
| Tabby | Win, Mac, Linux, Web | SSH, SFTP, Telnet | MIT | Hayır (topluluk) | Hayır: tek kişi için eşitleme |
| Apache Guacamole | Web (kendi sunucunuzda) | RDP, VNC, SSH, Telnet, K8s, SFTP | Apache-2.0 | Hayır (topluluk) | Sunucu tarafında, kullanıcı ve gruba göre |
| Teleport | Win, Mac, Linux, Web | SSH, RDP, K8s, SQL, HTTP | AGPL-3.0 kaynak kodu, ticari ikili dosyalar | Evet (Gravitational) | Evet: roller erişim verir |

Her rakibin satırı kendi sitesinden, belgelerinden, fiyatlandırma sayfasından ya da deposundan
18 Aralık 2026'da, *Ekip çalışma alanları* sütunu ise 29 Aralık 2026'da okunarak hazırlanmıştır.
*Belirtilmemiş*, o sayfaların bu konuda hiçbir şey söylemediği anlamına gelir; uygulamanın böyle bir
savunması olmadığı anlamına gelmez. *Kurumsal destek*, uygulamayı bir şirketin geliştirip sattığı
anlamına gelir. *Ekip çalışma alanları*, birden çok kişinin tek bir bağlantı kümesini paylaşması
demektir; *Ücretli*, bunun yalnızca ücretli bir planda bulunduğu anlamına gelir. Ony'nin geride kaldığı
yerler: telefon uygulaması yok, role göre erişimli bir ekip kasası yok, Telnet ya da seri bağlantı yok.

## mRemoteNG veya mRemoteNXT'den geçiş

Ony onlarla geriye dönük uyumlu değildir, ama bağlantılarınızı taşır:

- **`confCons.xml` dosyanızı Ony'de açın.** 2.5 ile 2.9 arası şemalardaki mRemoteNG ve mRemoteNXT
  dosyaları, şifreli parolaları da dahil olmak üzere (AES-GCM ve 1.75 ile daha eski sürümlerin AES-CBC'si)
  okunur.
- **Yanına bir `.ony` oluşturulur.** Ony dosyayı `<name>.ony` olarak dönüştürür ve o andan itibaren onunla
  çalışır. `confCons.xml` dosyasına asla yazılmaz; böylece mRemoteNG onu kullanmaya devam edebilir.
- **Yerleşik parolalar.** Yalnızca mRemoteNG'nin yerleşik parolasıyla korunan bir dosya, siz ona kendine
  ait bir ana parola verene kadar salt okunur açılır.
- **Şifreleme.** İçe aktarılan dosyalar, siz *File › Change encryption…* içinde Argon2id'yi seçene kadar
  mRemoteNG'nin PBKDF2 anahtar türetme yöntemini korur.

## Bağlantı dosyası

Bir `.ony`, bir `confCons.xml` ile aynı ağacı YAML olarak yazılmış şekilde tutar; böylece okunabilir, elle
düzenlenebilir ve bir diff içinde incelenebilir. İçindeki parolalar şifreli kalır ve son satır onun
imzasıdır. Biçim [docs/ONY_FORMAT.md](../ONY_FORMAT.md) dosyasında tanımlanmıştır.

Bir yol verilmeden başlatıldığında Ony, yapılandırma klasöründeki `connections.ony` dosyasını açar. Bu
yoksa oradaki bir `confCons.xml` dosyasını açar; o da yoksa yeni, rastgele bir ana parolayla boş bir
`connections.ony` oluşturur:

| İşletim sistemi | Klasör |
|---|---|
| macOS | `~/Library/Application Support/Ony` |
| Windows | `%APPDATA%\Ony` |
| Linux ve diğerleri | `$XDG_CONFIG_HOME/ony` veya `~/.config/ony` |

Klasör yalnızca size özeldir (0700), dosya da öyle (0600). `ONY_PASSWORD` ana parolayı sormadan verir.
`ONY_TEST_PROFILE=<folder>` testler için, gizli bilgiler de dahil olmak üzere her şeyi o klasöre taşır.

## Derleme ve test

Derlemeler, hedefledikleri makinede `scripts/build.sh` ile çalıştırılır (macOS, Linux ya da Git
Bash/MSYS2 altında Windows). Betik ana makine için derler ve ikili dosyaları ve bir `BUILDINFO`
dosyasını `dist/<target>/` içine koyar:

```bash
scripts/build.sh                 # release build
scripts/build.sh --test          # plus format check, clippy and all tests
scripts/build.sh --test-servers  # --test, with database, SFTP and VNC servers in Docker
scripts/build.sh --debug         # debug build
scripts/build.sh --package       # plus the packages for this OS, in dist/
scripts/build.sh --help          # all options
```

Windows'ta `scripts\build.ps1` aynı `build.sh` betiğini PowerShell'den ya da cmd'den, aynı seçeneklerle,
Git for Windows'un bash'inde (ya da MSYS2'ninkinde, asla WSL'ninkinde değil) çalıştırır:

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build.ps1 --debug --test
```

Paketleme:

- `scripts/package-macos.sh`: .app ve DMG; Developer ID imzalama, notarization, Sparkle.
- `scripts/package-windows.ps1`: cargo-wix üzerinden MSI; Authenticode, WinSparkle.
- `scripts/package-linux.sh`: AppImage, .deb, .rpm, Arch paketi ve Flatpak.

Bu betikler imzalama ve güncelleme ayarlarını ortamdan okur; ayarlar her betiğin en üstünde
listelenmiştir. Bir macOS sürümü [docs/MACOS_RELEASE.md](../MACOS_RELEASE.md) dosyasında anlatıldığı gibi
`scripts/release-macos.sh` ile, bir Windows sürümü [docs/WINDOWS_RELEASE.md](../WINDOWS_RELEASE.md)
dosyasında anlatıldığı gibi `scripts/release_windows.ps1` ile, imzasız bir Linux sürümü de
[docs/LINUX_RELEASE.md](../LINUX_RELEASE.md) dosyasında anlatıldığı gibi `scripts/release-linux.sh` ile
hazırlanır.

Her paketleme betiği önce `dist/` içinde kodun şu anki hâlinin bir sürüm derlemesi olup olmadığını
denetler, yoksa bir tane derler (`scripts/ensure-build.sh`). Uygulama simgeleri
`packaging/icon/source.jpg` dosyasından `scripts/make-icons.sh` ile üretilir.

Sürümler sabitlenmiştir: Rust `rust-toolchain.toml` içinde, kütüphaneler de kök dizindeki `Cargo.toml`
ve `Cargo.lock` içinde. Sistem ön koşulları [build/deps.env](../../build/deps.env) dosyasındadır:
- **macOS:** Metal araç zinciriyle birlikte tam Xcode.
- **Windows:** MSVC ve WebView2 Runtime.
- **Linux:** GPUI'nin bağladığı kütüphaneler (xkbcommon, Wayland, X11/xcb, Vulkan yükleyicisi, fontconfig,
  freetype).

`scripts/install-deps.sh --check` neyin eksik olduğunu bildirir; `scripts/build.sh
--install-deps` de Linux paketlerini kurar.

Fuzz testi (`tests/mutation.rs`) sabit bir tohum kullanır. `ONY_FUZZ_SEED=random` yeni bir tohum dener,
`ONY_FUZZ_ROUNDS` da girdi sayısını belirler; bir hata tohumu ve girdiyi yazdırır.

Geliştirme planı [docs/ONY_DEVPLAN.md](../ONY_DEVPLAN.md) dosyasındadır.

## Lisans

GPL-2.0-or-later; bkz. [LICENSE](../../LICENSE) ve [NOTICE](../../NOTICE).

Arayüz ve terminal, yerleşik olarak gelen ve SIL Open Font License 1.1 altında lisanslanan IBM Plex Mono
yazı tipini kullanır: bkz. [crates/ony-app/fonts](../../crates/ony-app/fonts/README.md). Tema Tokyo Night'tır;
sisteme göre koyu ya da açık, renkleri enkia'nın Tokyo Night temasından (MIT).

## Sceptive hakkında

<a href="https://www.sceptive.com/">
  <img src="../sceptive/logo-on-white.png" alt="Sceptive" height="61">
</a>

Ony, [**Sceptive LLC**](https://www.sceptive.com/) tarafından geliştirilmektedir. Sceptive, küresel bir siber
savunma ağı, kuantum sonrası kriptografi ve gerçek dünyadan güvenlik uzmanlığıyla kuruluşların ve
işletmelerin siber dayanıklılığını güçlendirmelerine yardımcı olur.

| | |
|---|---|
| E-posta | [support@sceptive.com](mailto:support@sceptive.com) |
| LinkedIn | [linkedin.com/company/sceptive](https://www.linkedin.com/company/sceptive/) |
| Web | [sceptive.com](https://www.sceptive.com/) |
