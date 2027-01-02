//! Turkish for every English text. `{names}` are filled in by the program and stay as they are.
//!
//! Buttons say what to do ("Gizle"), hints say what something does ("gizler") and address the
//! reader as "siz". No plural after numbers, and no endings on filled-in names.

pub const TEXTS: &[(&str, &str)] = &[
    // The window.
    ("Show the controls", "Kontrolleri göster"),
    ("Hide", "Gizle"),
    (
        "Hide the controls. Hover the dancer and click ⚙ to get them back.",
        "Kontrolleri gizler. Geri getirmek için fareyi dansçının üzerine götürüp ⚙ simgesine \
         tıklayın.",
    ),
    ("Dancer", "Dansçı"),
    ("Dance move", "Dans hareketi"),
    ("Loading…", "Yükleniyor…"),
    ("No dancer", "Dansçı yok"),
    ("Settings", "Ayarlar"),
    ("Language", "Dil"),
    ("System ({language})", "Sistem ({language})"),
    ("Speed", "Hız"),
    ("When stopped", "Durunca"),
    ("Blend", "Kare geçişi"),
    (
        "Crossfade between the frames of sprite sheets",
        "Sprite sayfalarında kareler arasında yumuşak geçiş yapar",
    ),
    ("Reflect", "Yansıma"),
    ("Size", "Boyut"),
    ("Background", "Arka plan"),
    ("Hear the beat", "Ritmi dinle"),
    (
        "While the transport is stopped, dance to the beat heard in the incoming audio. The \
         standalone app always does. The light next to the MIDI light flashes on the beat.",
        "Çalma durmuşken, gelen seste duyulan ritme göre dans eder. Bağımsız uygulama bunu her \
         zaman yapar. MIDI ışığının yanındaki ışık her vuruşta yanıp söner.",
    ),
    ("Sync changes", "Değişimleri eşitle"),
    (
        "Finish the current row before switching to another move",
        "Başka bir harekete geçmeden önce geçerli satırı tamamlar",
    ),
    ("Mirror", "Aynala"),
    ("Pixel art", "Piksel sanatı"),
    (
        "Sharp pixels instead of smooth scaling",
        "Yumuşak ölçekleme yerine keskin pikseller",
    ),
    ("Follow harmony", "Armoniyi izle"),
    (
        "Use music theory: find the key and the chords in the incoming MIDI notes (or in the \
         audio, when no notes come in), and give every step of the key its own move. The dance \
         then follows the chord progression, and 3D dancers look sad on minor chords.",
        "Müzik teorisini kullanır: Gelen MIDI notalarındaki (nota gelmiyorsa sesteki) tonu ve \
         akorları bulur, tonun her derecesine kendi hareketini verir. Böylece dans akor \
         yürüyüşünü izler, 3B dansçılar da minör akorlarda üzgün görünür.",
    ),
    ("Show", "Göster"),
    ("Chord wheel", "Akor çarkı"),
    (
        "A chord wheel for each chord heard, over the stage: the newest in front, the ones \
         before behind it, fading away.\n\nDrag beside the dancer to move the wheels. Drag with \
         the right button to turn the camera they are seen through, which fans out the wheels \
         behind or tucks them in. Drag with the middle button, or with Shift and the right one, \
         to turn the wheels away from you. Double-click with a button to put back what it \
         changes.",
        "Sahnenin üzerinde, duyulan her akor için bir akor çarkı: En yenisi önde, öncekiler \
         giderek silinerek arkasında durur.\n\nÇarkları taşımak için dansçının yanından \
         sürükleyin. Sağ tuşla sürüklemek çarklara bakan kamerayı çevirir; arkadaki çarklar \
         yana açılır ya da öndekinin arkasında toplanır. Orta tuşla ya da Shift ve sağ tuşla \
         sürüklemek çarkları sizden öteye çevirir. Bir tuşla çift tıklamak, o tuşun değiştirdiğini \
         ilk hâline getirir.",
    ),
    ("Spectrogram", "Spektrogram"),
    (
        "The notes heard from C3 to B6 over the last 25 seconds, with each chord boxed and named \
         in its color, and the MIDI notes marked.",
        "Son 25 saniyede C3 ile B6 arasında duyulan notalar. Her akor kendi renginde çerçevelenip \
         adlandırılır, MIDI notaları da işaretlenir.",
    ),
    ("Spotlights", "Spot ışıkları"),
    (
        "Four spotlights in the colors of the last four chords heard, the newest on the right as \
         in the spectrogram. Their beams sweep with the beat and follow the dancer's hands and \
         feet, and light the dancer as they pass.",
        "Son duyulan dört akorun renklerinde dört spot ışığı; spektrogramdaki gibi en yenisi \
         sağdadır. Işık hüzmeleri ritimle gezinir, dansçının ellerini ve ayaklarını izler, \
         üzerinden geçerken dansçıyı aydınlatır.",
    ),
    ("Podium", "Podyum"),
    (
        "Stand the dancer on a podium: choose which below",
        "Dansçıyı bir podyuma çıkarır: Hangisi olacağını aşağıdan seçin",
    ),
    ("Chord colors", "Akor renkleri"),
    (
        "The color of each place on the chord wheel: a major chord, with its relative minor a \
         shade darker and the diminished chord beside them darker still.",
        "Akor çarkındaki her yerin rengi: Majör akor bu renkte, ilgili minörü bir ton daha koyu, \
         yanlarındaki eksiltilmiş akor ise daha da koyu görünür.",
    ),
    ("{major}, {minor} and {diminished}", "{major}, {minor} ve {diminished}"),
    ("Reset", "Sıfırla"),
    (
        "What the dancer stands on when Podium is on, here or on the desktop. Put more podiums in \
         the podium folder (glTF, VRM, OBJ or MMD models), or download one.",
        "Podyum açıkken dansçının burada ya da masaüstünde üzerinde durduğu sahne. Podyum \
         klasörüne yeni podyumlar (glTF, VRM, OBJ ya da MMD modelleri) koyabilir veya bir podyum \
         indirebilirsiniz.",
    ),
    ("Open podium folder", "Podyum klasörünü aç"),
    ("Paste a link to a podium", "Podyum bağlantısını yapıştırın"),
    (
        "A link to a .glb, .gltf, .vrm, .obj, .pmx or .pmd file, or a .zip with one",
        ".glb, .gltf, .vrm, .obj, .pmx ya da .pmd dosyasına veya bunlardan birini içeren bir .zip \
         dosyasına bağlantı",
    ),
    ("Downloading…", "İndiriliyor…"),
    ("Download", "İndir"),
    (
        "Download the podium into the podium folder and choose it",
        "Podyumu podyum klasörüne indirir ve seçer",
    ),
    ("Downloaded {name}.", "{name} indirildi."),
    ("Notes select moves", "Notalar hareket seçer"),
    (
        "A note-on picks a move: the base note plays the first move, the next semitone the \
         second, and so on. Off while the moves follow the harmony.",
        "Çalınan nota bir hareket seçer: İlk nota birinci hareketi, bir yarım ses üstü ikincisini \
         oynatır ve böyle devam eder. Hareketler armoniyi izlerken kapalıdır.",
    ),
    ("starting at", "ilk nota"),
    ("MIDI channels", "MIDI kanalları"),
    (
        "The channels whose notes pick moves, make the dancer dance and give the chords. Notes on \
         the others pass through untouched. A channel lights up when MIDI comes in on it.",
        "Notaları hareket seçen, dansçıyı dans ettiren ve akorları veren kanallar. Diğer \
         kanallardaki notalar olduğu gibi geçer. MIDI gelen kanalın numarası yanar.",
    ),
    ("All", "Tümü"),
    ("None", "Hiçbiri"),
    ("Notes then only pass through", "Notalar bu durumda yalnızca geçer"),
    (
        "Channel {channel}. Click to listen to it or not, shift-click to listen to it alone.",
        "Kanal {channel}. Dinlemek ya da dinlememek için tıklayın, yalnızca bunu dinlemek için \
         Shift ile tıklayın.",
    ),
    ("Audio channels", "Ses kanalları"),
    (
        "The input channels the beat and the chords are heard in. With None, the beat comes from \
         the host and the chords from MIDI notes. Notes and audio pass through on every channel \
         either way.",
        "Ritmin ve akorların dinlendiği giriş kanalları. Hiçbiri seçiliyken ritim DAW'dan, \
         akorlar MIDI notalarından alınır. Notalar ve ses her durumda bütün kanallardan geçer.",
    ),
    ("MIDI thru", "MIDI geçişi"),
    ("Send incoming MIDI on to the MIDI output", "Gelen MIDI verisini MIDI çıkışına iletir"),
    ("Audio thru", "Ses geçişi"),
    (
        "Send incoming audio on to the output. Off outputs silence",
        "Gelen sesi çıkışa iletir. Kapalıyken çıkış sessizdir",
    ),
    ("Rescan", "Yeniden tara"),
    (
        "Look for new sprite sheets, models and podiums",
        "Yeni sprite sayfalarını, modelleri ve podyumları arar",
    ),
    ("Open dancer folder", "Dansçı klasörünü aç"),
    ("1 dancer found", "1 dansçı bulundu"),
    ("{count} dancers found", "{count} dansçı bulundu"),
    ("Check for updates", "Güncellemeleri denetle"),
    (
        "Once a day, when this window opens, ask GitHub whether a newer version is out. Nothing \
         else is sent.",
        "Günde bir kez, bu pencere açıldığında GitHub'a daha yeni bir sürüm olup olmadığını \
         sorar. Başka hiçbir şey gönderilmez.",
    ),
    ("Guide", "Rehber"),
    ("Walk through the first steps again", "İlk adımları yeniden gösterir"),
    ("Fossy Dancer {version} is out.", "Fossy Dancer {version} yayımlandı."),
    ("Download it", "İndir"),
    // The lights and what is heard.
    ("MIDI input", "MIDI girişi"),
    (
        "MIDI input. Last note: {note} on channel {channel}",
        "MIDI girişi. Son nota: {note}, kanal {channel}",
    ),
    (
        "MIDI input. Last note: {note} on channel {channel}, which the dancer does not listen to",
        "MIDI girişi. Son nota: {note}, kanal {channel}. Dansçı bu kanalı dinlemiyor",
    ),
    ("Beat: {tempo} BPM, from the host", "Ritim: {tempo} BPM, DAW'dan"),
    ("Beat: {tempo} BPM, heard in the audio", "Ritim: {tempo} BPM, seste duyuldu"),
    (
        "Beat: none. The transport is stopped and no steady beat is heard.",
        "Ritim yok. Çalma durmuş ve düzenli bir vuruş duyulmuyor.",
    ),
    ("♪ {heard}, from MIDI", "♪ {heard}, MIDI notalarından"),
    ("♪ {heard}, from the audio", "♪ {heard}, sesten"),
    ("♪ Listening for chords…", "♪ Akorlar dinleniyor…"),
    ("{tonic} major", "{tonic} majör"),
    ("{tonic} minor", "{tonic} minör"),
    // The desktop dancer.
    ("Show on desktop", "Masaüstünde göster"),
    (
        "Let the dancer dance on your desktop, in a window of its own with a transparent \
         background and no frame. Drag it to move it, scroll over it to resize it, and \
         right-click it for more.",
        "Dansçı masaüstünüzde, arka planı saydam ve çerçevesiz kendi penceresinde dans eder. \
         Taşımak için sürükleyin, boyutunu değiştirmek için üzerinde fare tekerleğini çevirin, \
         diğer seçenekler için sağ tıklayın.",
    ),
    ("Always on top", "Her zaman üstte"),
    ("Click-through", "Tıklamaları geçir"),
    (
        "Clicks go through the dancer to the windows below. Turn this off here to move the dancer \
         again.",
        "Tıklamalar dansçının içinden geçip alttaki pencerelere gider. Dansçıyı yeniden taşımak \
         için bunu buradan kapatın.",
    ),
    ("On the desktop:", "Masaüstünde:"),
    (
        "Stand the desktop dancer on the podium chosen under Settings",
        "Masaüstündeki dansçıyı Ayarlar altında seçilen podyuma çıkarır",
    ),
    (
        "Four spotlights in the colors of the last four chords heard, the newest on the right as \
         in the spectrogram. Their beams sweep with the beat and follow the dancer's hands and \
         feet.",
        "Son duyulan dört akorun renklerinde dört spot ışığı; spektrogramdaki gibi en yenisi \
         sağdadır. Işık hüzmeleri ritimle gezinir, dansçının ellerini ve ayaklarını izler.",
    ),
    ("Bigger", "Büyüt"),
    ("Smaller", "Küçült"),
    (
        "Choose the podium in Fossy Dancer's window",
        "Podyumu Fossy Dancer penceresinden seçin",
    ),
    (
        "In the colors of the last four chords heard",
        "Son duyulan dört akorun renklerinde",
    ),
    (
        "Turn this off in Fossy Dancer's window to move the dancer again",
        "Dansçıyı yeniden taşımak için bunu Fossy Dancer penceresinden kapatın",
    ),
    (
        "The desktop dancer stopped unexpectedly.",
        "Masaüstü dansçısı beklenmedik bir şekilde durdu.",
    ),
    (
        "Could not start the desktop dancer ({file}): {err}",
        "Masaüstü dansçısı başlatılamadı ({file}): {err}",
    ),
    ("Desktop dancer: {text}", "Masaüstü dansçısı: {text}"),
    (
        "Could not find the Fossy Dancer app, which shows the desktop dancer. Install it as the \
         README describes, or set FOSSY_DANCER_BIN to its location.",
        "Masaüstü dansçısını gösteren Fossy Dancer uygulaması bulunamadı. Uygulamayı README \
         dosyasında anlatıldığı gibi kurun ya da FOSSY_DANCER_BIN değişkenine konumunu yazın.",
    ),
    ("could not open a window: {err}", "pencere açılamadı: {err}"),
    ("the window could not be created", "pencere oluşturulamadı"),
    ("no suitable OpenGL setup: {err}", "uygun bir OpenGL yapılandırması yok: {err}"),
    (
        "no OpenGL 3.2 or OpenGL ES 3.0: {err}",
        "OpenGL 3.2 ya da OpenGL ES 3.0 yok: {err}",
    ),
    (
        "this computer offers only OpenGL {version}, and 3.2 is needed",
        "bu bilgisayar yalnızca OpenGL {version} sunuyor, 3.2 gerekiyor",
    ),
    // The guide.
    ("Welcome to Fossy Dancer", "Fossy Dancer'a hoş geldiniz"),
    (
        "A dancer that moves in time with your music. These few steps show you around, and the \
         dancer below follows along as you change things.",
        "Müziğinizin ritmine ayak uyduran bir dansçı. Bu birkaç adım size programı tanıtır; siz bir \
         şeyleri değiştirdikçe aşağıdaki dansçı da buna uyar.",
    ),
    ("Pick a dancer", "Bir dansçı seçin"),
    (
        "The stick figure comes built in. To add your own, put sprite sheets (a .png with its \
         .txt), VRM and MMD models, and dance motions (.vmd, .vrma, .bvh, .fbx) in the dancer \
         folder, then press Rescan.",
        "Çöp adam hazır gelir. Kendinizinkileri eklemek için sprite sayfalarını (.png ve .txt \
         dosyası), VRM ve MMD modellerini ve dans hareketlerini (.vmd, .vrma, .bvh, .fbx) dansçı \
         klasörüne koyup Yeniden tara düğmesine basın.",
    ),
    ("Let it hear the music", "Müziği duymasını sağlayın"),
    (
        "Send music into this app's audio input: on Linux, connect a player's output to it in a \
         patchbay such as qpwgraph. The dancer finds the beat and dances along.",
        "Bu uygulamanın ses girişine müzik gönderin: Linux'ta, qpwgraph gibi bir bağlantı \
         panelinde bir oynatıcının çıkışını bu girişe bağlayın. Dansçı ritmi bulur ve dans eder.",
    ),
    (
        "Put Fossy Dancer on a track that plays audio, after its instrument, or on the master \
         bus. While the song plays it dances to the song's tempo; while it is stopped, to the \
         beat it hears.",
        "Fossy Dancer'ı ses çalan bir kanala (track), enstrümandan sonraya ya da ana çıkışa \
         (master) ekleyin. Şarkı çalarken şarkının temposuna, çalma durduğunda ise duyduğu ritme \
         göre dans eder.",
    ),
    ("from", "kaynak:"),
    ("Choose the moves", "Hareketleri seçin"),
    (
        "A note picks a move: C4 plays the first move, C#4 the second, and so on. Or turn on \
         Follow harmony to give every chord of the song its own move.",
        "Her nota bir hareket seçer: C4 ilk hareketi, C#4 ikincisini oynatır ve böyle devam eder. \
         Armoniyi izle seçeneğini açarsanız şarkının her akorunun kendi hareketi olur.",
    ),
    ("Lights up when MIDI comes in", "MIDI geldiğinde yanar"),
    ("See the harmony", "Armoniyi görün"),
    (
        "Fossy Dancer can show the chords it hears: a chord wheel for each, a spectrogram of the \
         notes with each chord boxed in its color, and four spotlights in the colors of the last \
         four chords. Pick the colors too, and stand the dancer on a podium.",
        "Fossy Dancer duyduğu akorları gösterebilir: her biri için bir akor çarkı, her akorun \
         kendi renginde çerçevelendiği bir nota spektrogramı ve son dört akorun renklerinde dört \
         spot ışığı. Renkleri de seçebilir, dansçıyı bir podyuma çıkarabilirsiniz.",
    ),
    (
        "Drag beside the dancer to move the chord wheels, with the right button to fan them out, \
         and with the middle button to tilt them.",
        "Akor çarklarını taşımak için dansçının yanından, yelpaze gibi açmak için sağ tuşla, \
         eğmek için orta tuşla sürükleyin.",
    ),
    ("Dance on your desktop", "Masaüstünüzde dans"),
    (
        "The dancer can also leave this window and dance on your desktop, over your other \
         windows, on its own or on a podium under spotlights. Drag it to move it, scroll over it \
         to resize it, and right-click it for more.",
        "Dansçı bu pencereden çıkıp masaüstünüzde, diğer pencerelerinizin üzerinde de dans \
         edebilir: tek başına ya da spot ışıkları altında bir podyumda. Taşımak için sürükleyin, \
         boyutunu değiştirmek için üzerinde fare tekerleğini çevirin, diğer seçenekler için sağ \
         tıklayın.",
    ),
    ("You're all set", "Her şey hazır"),
    (
        "Settings holds everything else: speed, size, mirror, background and more. Hide the \
         controls to capture just the stage, in OBS for example. The Guide button under Settings \
         brings these steps back.",
        "Geri kalan her şey Ayarlar altında: hız, boyut, aynalama, arka plan ve daha fazlası. \
         Yalnızca sahneyi yakalamak için (örneğin OBS ile) kontrolleri gizleyin. Ayarlar \
         altındaki Rehber düğmesi bu adımları geri getirir.",
    ),
    ("Skip", "Atla"),
    ("Close the guide", "Rehberi kapatır"),
    ("Finish", "Bitir"),
    ("Next ›", "İleri ›"),
    ("‹ Back", "‹ Geri"),
    // Values of settings.
    ("Idle (first row)", "Bekle (ilk satır)"),
    ("Keep dancing", "Dansa devam et"),
    ("Freeze", "Dondur"),
    ("Left + right", "Sol + sağ"),
    ("Left", "Sol"),
    ("Right", "Sağ"),
    ("Dark", "Koyu"),
    ("Black", "Siyah"),
    ("White", "Beyaz"),
    ("Green screen", "Yeşil perde"),
    ("Blue screen", "Mavi perde"),
    ("Magenta screen", "Macenta perde"),
    // Dancers, moves and podiums.
    ("Doodle (built-in)", "Doodle (yerleşik)"),
    ("{name} (3D)", "{name} (3B)"),
    ("Waiting", "Bekleme"),
    ("Bounce", "Zıplama"),
    ("Sway", "Salınma"),
    ("Raise the roof", "Eller havaya"),
    ("Kick", "Tekme"),
    ("Clap", "Alkış"),
    ("Spin", "Dönüş"),
    ("Wave", "El sallama"),
    ("Move {number}", "Hareket {number}"),
    ("Round stage (built in)", "Yuvarlak sahne (yerleşik)"),
    // Who made a model, and its terms.
    ("Untitled model", "Adsız model"),
    ("{title} by {authors}", "{title}, yapımcısı: {authors}"),
    ("avatar use: {who}", "avatar kullanımı: {who}"),
    ("commercial use: {how}", "ticari kullanım: {how}"),
    ("credit required", "yapımcısının belirtilmesi gerekli"),
    ("only the author", "yalnızca yapımcısı"),
    ("only licensed people", "yalnızca izin verilen kişiler"),
    ("everyone", "herkes"),
    ("unknown", "bilinmiyor"),
    ("personal non-profit only", "yalnızca kişisel, kâr amacı gütmeden"),
    ("personal, including profit", "kişisel, kâr amaçlı da olabilir"),
    ("allowed, including corporations", "serbest, şirketler dahil"),
    ("allowed", "serbest"),
    ("not allowed", "izin yok"),
    ("redistribution prohibited", "yeniden dağıtım yasak"),
    ("custom license", "özel lisans"),
    ("license: {url}", "lisans: {url}"),
    (
        "MMD model: see the terms in its readme",
        "MMD modeli: koşullar için readme dosyasına bakın",
    ),
    // What went wrong with the dancer, its motions or the podium.
    (
        "Dancer \"{name}\" is not in {folder}. Showing the built-in dancer instead.",
        "“{name}” adlı dansçı şu klasörde yok: {folder}. Onun yerine yerleşik dansçı gösteriliyor.",
    ),
    (
        "Could not start loading the dancer: {err}",
        "Dansçının yüklenmesi başlatılamadı: {err}",
    ),
    (
        "Could not use these motions: {files}. Camera and face-only motions have no moves, and \
         BVH and FBX motions need an animated human skeleton.",
        "Şu hareket dosyaları kullanılamadı: {files}. Yalnızca kamera ya da yüz içeren dosyalarda \
         dans hareketi yoktur; BVH ve FBX dosyalarında ise hareketli bir insan iskeleti \
         bulunmalıdır.",
    ),
    (
        "Podium \"{name}\" is not in {folder}",
        "“{name}” adlı podyum şu klasörde yok: {folder}",
    ),
    (
        "{err}. Showing the built-in podium instead.",
        "{err}. Onun yerine yerleşik podyum gösteriliyor.",
    ),
    (
        "Could not start loading the podium: {err}",
        "Podyumun yüklenmesi başlatılamadı: {err}",
    ),
    ("The podium has no size", "Podyumun boyutu yok"),
    // Files.
    ("Could not read {file}: {err}", "{file} okunamadı: {err}"),
    ("Could not load {file}: {err}", "{file} yüklenemedi: {err}"),
    ("Could not create {file}: {err}", "{file} oluşturulamadı: {err}"),
    ("Could not write {file}: {err}", "{file} yazılamadı: {err}"),
    ("Could not save {file}: {err}", "{file} kaydedilemedi: {err}"),
    ("Could not open {file}: {err}", "{file} açılamadı: {err}"),
    ("{file} is too large to load", "{file} yüklenemeyecek kadar büyük"),
    // Downloads and archives.
    ("Could not start the download: {err}", "İndirme başlatılamadı: {err}"),
    ("Could not download it: {err}", "İndirilemedi: {err}"),
    (
        "Paste a link that starts with https://",
        "https:// ile başlayan bir bağlantı yapıştırın",
    ),
    (
        "The archive has no model in it: no .glb, .gltf, .vrm, .obj, .pmx or .pmd file",
        "Arşivde model yok: .glb, .gltf, .vrm, .obj, .pmx ya da .pmd dosyası bulunamadı",
    ),
    (
        "This is not a model Fossy Dancer reads: give a .glb, .gltf, .vrm, .obj, .pmx or .pmd \
         file, or a .zip with one",
        "Bu, Fossy Dancer'ın okuyabildiği bir model değil: .glb, .gltf, .vrm, .obj, .pmx ya da \
         .pmd dosyası veya bunlardan birini içeren bir .zip verin",
    ),
    (
        "This glTF file keeps its data in other files. Download the archive (.zip) with all of \
         them instead.",
        "Bu glTF dosyasının verileri başka dosyalarda. Bunun yerine hepsini içeren arşivi (.zip) \
         indirin.",
    ),
    ("The archive is truncated", "Arşivin sonu eksik"),
    ("This is not a ZIP archive, or it is broken", "Bu bir ZIP arşivi değil ya da bozuk"),
    ("ZIP64 archives are not supported", "ZIP64 arşivleri desteklenmiyor"),
    ("The archive has too many files", "Arşivde çok fazla dosya var"),
    ("The archive's directory is broken", "Arşivin dizini bozuk"),
    ("The archive unpacks to more than 1 GiB", "Arşiv açılınca 1 GiB sınırını aşıyor"),
    ("{name} in the archive is encrypted", "Arşivdeki {name} şifreli"),
    ("{name} in the archive is broken", "Arşivdeki {name} bozuk"),
    ("{name} in the archive is truncated", "Arşivdeki {name} dosyasının sonu eksik"),
    (
        "{name} in the archive is packed in a way not supported ({method})",
        "Arşivdeki {name} desteklenmeyen bir yöntemle sıkıştırılmış ({method})",
    ),
    ("{name} in the archive is damaged", "Arşivdeki {name} hasarlı"),
    // Sprite sheets.
    (
        "The image is {width}x{height} pixels, too small for a sheet of {columns} columns",
        "Görsel {width}x{height} piksel; {columns} sütunlu bir sayfa için fazla küçük",
    ),
    ("This sheet loaded, but {problems}.", "Bu sayfa yüklendi, ancak {problems}."),
    (
        "its width ({width}) is not a multiple of {columns}",
        "genişliği ({width}) {columns} sütuna tam bölünmüyor",
    ),
    (
        "its height ({height}) is not a multiple of its {rows} rows",
        "yüksekliği ({height}) {rows} satıra tam bölünmüyor",
    ),
    (
        "there is no .txt file with row names, so {rows} rows were assumed",
        "satır adlarını içeren bir .txt dosyası yok, bu yüzden {rows} satır olduğu varsayıldı",
    ),
    (
        "its .txt file has no usable row names, so {rows} rows were assumed",
        ".txt dosyasında kullanılabilir satır adı yok, bu yüzden {rows} satır olduğu varsayıldı",
    ),
    // 3D models.
    ("This model loaded, but {problems}.", "Bu model yüklendi, ancak {problems}."),
    (
        "{count} of its textures could not be read",
        "dokularının {count} tanesi okunamadı",
    ),
    (
        "{count} of its images could not be read",
        "görsellerinin {count} tanesi okunamadı",
    ),
    (
        "these textures could not be read: {files}",
        "şu dokular okunamadı: {files}",
    ),
    (
        "{count} parts that are not triangle meshes were skipped",
        "üçgenlerden oluşmayan {count} parça atlandı",
    ),
    (
        "some of its triangles point at vertices it does not have",
        "bazı üçgenleri var olmayan köşelere işaret ediyor",
    ),
    ("The model has no visible meshes", "Modelde görünen bir ağ (mesh) yok"),
    (
        "This glTF file is not a VRM model (it has no VRM extension)",
        "Bu glTF dosyası bir VRM modeli değil (VRM eklentisi yok)",
    ),
    (
        "The model's humanoid rig is missing bones: {bones}",
        "Modelin insan iskeletinde şu kemikler eksik: {bones}",
    ),
    (
        "Node {child} has more than one parent",
        "{child} numaralı düğümün birden fazla üst düğümü var",
    ),
    (
        "A skin has fewer inverse bind matrices than joints",
        "Bir kaplamada (skin) eklem sayısından az ters bağlama matrisi var",
    ),
    (
        "A mesh's vertex attributes have different lengths",
        "Bir ağın (mesh) köşe verilerinin uzunlukları birbirinden farklı",
    ),
    ("This is not a binary glTF (.glb/.vrm) file", "Bu, ikili bir glTF (.glb/.vrm) dosyası değil"),
    (
        "glTF version {version} is not supported, only version 2",
        "glTF {version} sürümü desteklenmiyor, yalnızca 2 sürümü destekleniyor",
    ),
    ("Only glTF 2.0 files are supported", "Yalnızca glTF 2.0 dosyaları destekleniyor"),
    ("The file is truncated", "Dosyanın sonu eksik"),
    ("The file has no JSON chunk", "Dosyada JSON bölümü yok"),
    ("The file's JSON is broken: {err}", "Dosyanın JSON bölümü bozuk: {err}"),
    ("The file's glTF structure is broken: {err}", "Dosyanın glTF yapısı bozuk: {err}"),
    ("Buffer {index}: {err}", "Arabellek {index}: {err}"),
    ("Buffer {index} has no data", "Arabellek {index} için veri yok"),
    ("Buffer view {index} does not exist", "Arabellek görünümü {index} yok"),
    (
        "Buffer view {index} uses buffer {other}, which was not read",
        "Arabellek görünümü {index}, okunmamış {other} numaralı arabelleği kullanıyor",
    ),
    (
        "Buffer view {index} lies outside the file",
        "Arabellek görünümü {index} dosyanın dışına taşıyor",
    ),
    ("Accessor {index} does not exist", "Erişici (accessor) {index} yok"),
    (
        "Accessor {index} has an unknown type {kind}",
        "Erişici (accessor) {index} bilinmeyen bir türde: {kind}",
    ),
    (
        "Accessor {index} has {available} components where {components} were expected",
        "Erişici (accessor) {index} için {components} bileşen beklenirken {available} bileşen var",
    ),
    (
        "Accessor {index} has an unknown component type",
        "Erişici (accessor) {index} için bileşen türü bilinmiyor",
    ),
    ("Accessor {index} is too large", "Erişici (accessor) {index} fazla büyük"),
    (
        "Accessor {index} reads outside its buffer view",
        "Erişici (accessor) {index} arabellek görünümünün dışını okuyor",
    ),
    (
        "Accessor {index} has unknown sparse index types",
        "Erişici (accessor) {index} için seyrek dizin türü bilinmiyor",
    ),
    (
        "Accessor {index} has broken sparse indices",
        "Erişici (accessor) {index} için seyrek dizinler bozuk",
    ),
    (
        "Accessor {index} has broken sparse values",
        "Erişici (accessor) {index} için seyrek değerler bozuk",
    ),
    (
        "Accessor {index} has a sparse index out of range",
        "Erişici (accessor) {index} için seyrek bir dizin aralık dışında",
    ),
    ("Image {index} does not exist", "Görsel {index} yok"),
    ("Image {index} is not stored inside the file", "Görsel {index} dosyanın içinde değil"),
    ("A data URI has no data", "Bir veri bağlantısında (data URI) veri yok"),
    (
        "A data URI is not valid base64",
        "Bir veri bağlantısı (data URI) geçerli base64 değil",
    ),
    ("{uri} is not inside the file", "{uri} dosyanın içinde değil"),
    (
        "{uri} is not a file next to the model",
        "{uri} modelin yanında duran bir dosya değil",
    ),
    ("the file is too large", "dosya fazla büyük"),
    ("a vertex position is broken", "bir köşenin konumu bozuk"),
    ("a vertex normal is broken", "bir köşenin normali bozuk"),
    (
        "a face points at a vertex that does not exist",
        "bir yüzey var olmayan bir köşeye işaret ediyor",
    ),
    ("the model has too many vertices", "modelde çok fazla köşe var"),
    ("the file has no faces", "dosyada hiç yüzey yok"),
    ("the model has no visible faces", "modelde görünen bir yüzey yok"),
    ("The model has no bones", "Modelde kemik yok"),
    (
        "The model has no upper body bone (上半身), so it cannot dance",
        "Modelde üst gövde kemiği (上半身) yok, bu yüzden dans edemez",
    ),
    (
        "The model lacks MMD's standard bones for {bones}, so it cannot dance",
        "Modelde MMD'nin şu standart kemikleri yok, bu yüzden dans edemez: {bones}",
    ),
    ("This is not a PMX or PMD model", "Bu bir PMX ya da PMD modeli değil"),
    ("the file ends too soon", "dosya erken bitiyor"),
    (
        "a count in the file is larger than the file",
        "dosyadaki bir sayı dosyanın kendisinden büyük",
    ),
    ("a text has a negative length", "bir metnin uzunluğu negatif"),
    ("a vertex index is negative", "bir köşe numarası negatif"),
    ("a vertex index is too large", "bir köşe numarası fazla büyük"),
    ("PMX version {version} is not supported", "PMX {version} sürümü desteklenmiyor"),
    ("the PMX header is incomplete", "PMX başlığı eksik"),
    (
        "the PMX header has an unknown index size",
        "PMX başlığındaki dizin boyutu bilinmiyor",
    ),
    ("unknown vertex weight type {kind}", "bilinmeyen köşe ağırlığı türü: {kind}"),
    ("unknown morph type {kind}", "bilinmeyen biçim değişimi (morph) türü: {kind}"),
    ("The 3D shader did not compile: {log}", "3B gölgelendirici derlenemedi: {log}"),
    ("The 3D shader did not link: {log}", "3B gölgelendirici bağlanamadı: {log}"),
    (
        "Drawing 3D models needs OpenGL 3.2 or OpenGL ES 3.0",
        "3B modelleri çizmek için OpenGL 3.2 ya da OpenGL ES 3.0 gerekiyor",
    ),
    (
        "Could not create a 3D drawing surface (status {status})",
        "3B çizim yüzeyi oluşturulamadı (durum {status})",
    ),
    // Message boxes and the command line.
    (
        "Fossy Dancer could not open its window.\n\nIt draws with OpenGL 3.2, which this computer \
         does not seem to offer. {advice}\n\n({panic})",
        "Fossy Dancer penceresini açamadı.\n\nÇizim için OpenGL 3.2 gerekiyor, ancak bu \
         bilgisayarda yok gibi görünüyor. {advice}\n\n({panic})",
    ),
    (
        "Install the latest driver from the graphics card's maker (NVIDIA, AMD or Intel). Remote \
         desktops and virtual machines often have no OpenGL.",
        "Ekran kartı üreticisinin (NVIDIA, AMD ya da Intel) en yeni sürücüsünü kurun. Uzak \
         masaüstlerinde ve sanal makinelerde OpenGL çoğu zaman bulunmaz.",
    ),
    ("Virtual machines often have none.", "Sanal makinelerde çoğu zaman bulunmaz."),
    (
        "Fossy Dancer had to stop.\n\nPlease report this at {address}\n\n({panic})",
        "Fossy Dancer durmak zorunda kaldı.\n\nLütfen bunu şu adreste bildirin: \
         {address}\n\n({panic})",
    ),
    ("unknown error", "bilinmeyen hata"),
    ("Fossy Dancer options:", "Fossy Dancer seçenekleri:"),
    (
        "Show the dancer on the desktop from the start",
        "Dansçıyı baştan itibaren masaüstünde gösterir",
    ),
];
