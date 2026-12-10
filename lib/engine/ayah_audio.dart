// Listening to an ayah: recordings from EveryAyah (everyayah.com/data/<reciter>/SSSAAA.mp3), downloaded once and kept
// in the app's cache, played one ayah at a time.

import 'dart:async';
import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:just_audio/just_audio.dart';
import 'package:path_provider/path_provider.dart';

/// A reciter whose ayah-by-ayah recordings EveryAyah serves.
class Reciter {
  const Reciter(this.id, this.name, this.folder, {this.style});

  /// Saved in the settings.
  final String id;
  final String name;

  /// The reciter's folder on everyayah.com.
  final String folder;

  /// A word on the style, where it matters for memorizing ("Teaching": slow and clear).
  final String? style;
}

/// The reciters offered in Settings. Every folder was checked to serve 1:1, 2:282 and 114:6 (10 December 2026).
const reciters = <Reciter>[
  Reciter('alafasy', 'Mishary Rashid Alafasy', 'Alafasy_128kbps'),
  Reciter('husary', 'Mahmoud Khalil Al-Husary', 'Husary_128kbps'),
  Reciter('husary-teaching', 'Mahmoud Khalil Al-Husary', 'Husary_Muallim_128kbps', style: 'Teaching'),
  Reciter('minshawi', 'Mohamed Siddiq Al-Minshawi', 'Minshawy_Murattal_128kbps'),
  Reciter('abdul-basit', 'Abdul Basit Abdul Samad', 'Abdul_Basit_Murattal_192kbps'),
  Reciter('sudais', 'Abdurrahman As-Sudais', 'Abdurrahmaan_As-Sudais_192kbps'),
  Reciter('shuraim', 'Saud Ash-Shuraim', 'Saood_ash-Shuraym_128kbps'),
  Reciter('muaiqly', 'Maher Al-Muaiqly', 'MaherAlMuaiqly128kbps'),
  Reciter('ghamdi', 'Saad Al-Ghamdi', 'Ghamadi_40kbps'),
  Reciter('shatri', 'Abu Bakr Ash-Shatri', 'Abu_Bakr_Ash-Shaatree_128kbps'),
  Reciter('hudhaifi', 'Ali Al-Hudhaifi', 'Hudhaify_128kbps'),
  Reciter('ayyub', 'Muhammad Ayyub', 'Muhammad_Ayyoub_128kbps'),
  Reciter('dossari', 'Yasser Ad-Dossari', 'Yasser_Ad-Dussary_128kbps'),
  Reciter('suwayd-teaching', 'Ayman Suwayd', 'Ayman_Sowaid_64kbps', style: 'Teaching'),
];

const defaultReciterId = 'alafasy';

Reciter reciterById(String id) => reciters.firstWhere((r) => r.id == id, orElse: () => reciters.first);

String _three(int n) => n.toString().padLeft(3, '0');

/// Where EveryAyah keeps an ayah's recording.
Uri everyAyahUrl(Reciter r, int surah, int ayah) =>
    Uri.parse('https://everyayah.com/data/${r.folder}/${_three(surah)}${_three(ayah)}.mp3');

/// Gets an ayah's recording as a local file.
abstract interface class AyahSource {
  Future<String> fetch(Reciter reciter, int surah, int ayah);
}

/// Plays local recordings.
abstract interface class AudioOut {
  /// Completes when the recording has played to its end, or when [stop] is called.
  Future<void> play(String path);
  Future<void> pause();
  Future<void> resume();
  Future<void> stop();
  Future<void> dispose();
}

/// Downloads from EveryAyah into the app's cache directory, once per reciter and ayah.
class EveryAyahCache implements AyahSource {
  EveryAyahCache._() : _get = null;

  /// A cache that gets recordings with [get] instead of from EveryAyah (tests).
  @visibleForTesting
  EveryAyahCache.using(Future<String> Function(Reciter reciter, int surah, int ayah) get) : _get = get;

  static final shared = EveryAyahCache._();

  final Future<String> Function(Reciter reciter, int surah, int ayah)? _get;
  final _inFlight = <String, Future<String>>{};

  /// One download per recording, however many ask for it at once.
  @override
  Future<String> fetch(Reciter reciter, int surah, int ayah) {
    final key = '${reciter.folder}/$surah/$ayah';
    // A block body: `=> _inFlight.remove(key)` would return this very future, and whenComplete waits for what its
    // callback returns, so the fetch would wait for itself forever.
    return _inFlight[key] ??= (_get ?? _download)(reciter, surah, ayah).whenComplete(() {
      _inFlight.remove(key);
    });
  }

  Future<String> _download(Reciter reciter, int surah, int ayah) async {
    final dir = Directory('${(await getApplicationCacheDirectory()).path}/ayah-audio/${reciter.folder}');
    await dir.create(recursive: true);
    final file = File('${dir.path}/${_three(surah)}${_three(ayah)}.mp3');
    if (await file.exists() && await file.length() > 0) return file.path;
    final client = HttpClient()..connectionTimeout = const Duration(seconds: 15);
    try {
      final response = await (await client.getUrl(everyAyahUrl(reciter, surah, ayah)))
          .close()
          .timeout(const Duration(seconds: 30));
      if (response.statusCode != 200) throw HttpException('everyayah.com answered ${response.statusCode}');
      final part = File('${file.path}.part');
      await response.pipe(part.openWrite()).timeout(const Duration(seconds: 60));
      await part.rename(file.path);
      return file.path;
    } finally {
      client.close(force: true);
    }
  }

  /// Forgets a recording that would not play, so the next try downloads it again.
  Future<void> forget(String path) async {
    final f = File(path);
    if (await f.exists()) await f.delete();
  }
}

/// [AudioOut] with just_audio. The player is made on first use.
class JustAudioOut implements AudioOut {
  AudioPlayer? _player;
  StreamSubscription<ProcessingState>? _states;
  Completer<void>? _done;

  AudioPlayer get _p {
    final existing = _player;
    if (existing != null) return existing;
    final p = _player = AudioPlayer();
    _states = p.processingStateStream.listen((s) {
      if (s == ProcessingState.completed) _finish();
    });
    return p;
  }

  void _finish() {
    final d = _done;
    _done = null;
    if (d != null && !d.isCompleted) d.complete();
  }

  @override
  Future<void> play(String path) async {
    _finish();
    final done = _done = Completer<void>();
    await _p.setFilePath(path);
    unawaited(_p.play());
    return done.future;
  }

  @override
  Future<void> pause() async => _player?.pause();

  @override
  Future<void> resume() async {
    final p = _player;
    if (p != null) unawaited(p.play());
  }

  @override
  Future<void> stop() async {
    _finish();
    await _player?.stop();
  }

  @override
  Future<void> dispose() async {
    _finish();
    await _states?.cancel();
    await _player?.dispose();
    _player = null;
  }
}

/// Plays ayahs one at a time: a single ayah, the ayahs from one to the end of its surah (with the basmala first when
/// starting at ayah 1 of a surah that has it apart), and any of them over and over with [repeat].
class AyahPlayer extends ChangeNotifier {
  AyahPlayer({required this.source, required AudioOut Function() out, required this.ayahCount}) : _makeOut = out;

  final AyahSource source;
  final AudioOut Function() _makeOut;
  AudioOut? _out;
  AudioOut get _audio => _out ??= _makeOut();

  /// The number of ayahs in a surah.
  final int Function(int surah) ayahCount;

  Reciter reciter = reciters.first;

  /// The ayah being played (or fetched), null when nothing is.
  int? surah;
  int? ayah;

  /// The basmala is playing before [ayah] 1.
  bool basmala = false;
  bool loading = false;
  bool paused = false;

  /// Play the same ayah again when it ends.
  bool repeat = false;

  /// Go on to the next ayah when one ends.
  bool continuous = false;

  /// Why the last [listen] stopped early, for the screen to show once.
  String? error;

  int _run = 0;
  bool _disposed = false;

  bool get active => ayah != null;

  /// Plays [ayah] of [surah]; with [continuous], goes on to the end of the surah.
  Future<void> listen(int surah, int ayah, {bool continuous = false}) async {
    final run = ++_run;
    await _out?.stop();
    if (run != _run) return;
    this.surah = surah;
    this.ayah = ayah;
    this.continuous = continuous;
    paused = false;
    error = null;
    var a = ayah;
    var withBasmala = continuous && a == 1 && surah != 1 && surah != 9;
    while (run == _run) {
      basmala = withBasmala;
      loading = true;
      _changed();
      final String path;
      try {
        path = withBasmala ? await source.fetch(reciter, 1, 1) : await source.fetch(reciter, surah, a);
      } catch (e) {
        if (run == _run) _end(error: 'The recitation could not be downloaded. Check the internet connection.');
        return;
      }
      if (run != _run) return;
      loading = false;
      _changed();
      if (continuous && !withBasmala && a < ayahCount(surah)) {
        unawaited(source.fetch(reciter, surah, a + 1).then((_) {}, onError: (_) {}));
      }
      try {
        await _audio.play(path);
      } catch (e) {
        final s = source;
        if (s is EveryAyahCache) await s.forget(path);
        if (run == _run) _end(error: 'The recitation could not be played.');
        return;
      }
      if (run != _run) return;
      if (withBasmala) {
        withBasmala = false;
      } else if (repeat) {
        // The same ayah again.
      } else if (continuous && a < ayahCount(surah)) {
        a++;
        this.ayah = a;
      } else {
        break;
      }
    }
    if (run == _run) _end();
  }

  Future<void> togglePause() async {
    if (!active || loading) return;
    paused = !paused;
    _changed();
    await (paused ? _audio.pause() : _audio.resume());
  }

  void toggleRepeat() {
    repeat = !repeat;
    _changed();
  }

  Future<void> stop() async {
    _run++;
    if (active) _end();
    await _out?.stop();
  }

  void _end({String? error}) {
    surah = null;
    ayah = null;
    basmala = false;
    loading = false;
    paused = false;
    this.error = error;
    _changed();
  }

  void _changed() {
    if (!_disposed) notifyListeners();
  }

  @override
  void dispose() {
    _disposed = true;
    _run++;
    unawaited(_out?.dispose());
    super.dispose();
  }
}
