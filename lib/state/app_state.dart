import 'package:material_ui/material_ui.dart';
import 'package:shared_preferences/shared_preferences.dart';
import 'package:waiya/engine/ayah_audio.dart';
import 'package:waiya/data/pronunciation.dart';
import 'package:waiya/data/quran.dart';
import 'package:waiya/engine/recitation.dart';

enum ModelTier { lite, full }

/// Where the reader left off.
class LastPosition {
  const LastPosition(this.surah, this.ayah);
  final int surah;
  final int ayah;
}

/// User settings and the last reading position, persisted with shared_preferences.
class AppSettings extends ChangeNotifier {
  AppSettings._(this._prefs) {
    themeMode = ThemeMode.values.byName(_prefs?.getString('theme') ?? 'system');
    textSize = _prefs?.getDouble('textSize') ?? defaultTextSize;
    hifzDefault = _prefs?.getBool('hifzDefault') ?? false;
    modelTier = ModelTier.values.byName(_prefs?.getString('tier') ?? 'lite');
    reciterId = reciterById(_prefs?.getString('reciter') ?? defaultReciterId).id;
    pronunciation = Pronunciation.values.byName(_prefs?.getString('pronunciation') ?? 'off');
    developer = _prefs?.getBool('developer') ?? false;
    final s = _prefs?.getInt('lastSurah');
    final a = _prefs?.getInt('lastAyah');
    if (s != null && a != null) last.value = LastPosition(s, a);
  }

  static const defaultTextSize = 34.0;
  static const minTextSize = 24.0;
  static const maxTextSize = 52.0;

  final SharedPreferences? _prefs;

  late ThemeMode themeMode;
  late double textSize;
  late bool hifzDefault;
  late ModelTier modelTier;

  /// Whose recitation plays when you listen to an ayah ([reciters]).
  late String reciterId;

  /// The script the pronunciation under each word is written in, if shown.
  late Pronunciation pronunciation;

  /// Settings > Developer was unlocked in a release build (seven taps on the version in About). Debug builds always
  /// show it.
  late bool developer;

  /// Where the reader left off; its own notifier, so reading doesn't rebuild the app on every ayah.
  final ValueNotifier<LastPosition?> last = ValueNotifier(null);

  static Future<AppSettings> load() async {
    SharedPreferences? p;
    try {
      p = await SharedPreferences.getInstance();
    } catch (_) {}
    return AppSettings._(p);
  }

  /// Settings that are not saved anywhere (tests).
  AppSettings.memory() : _prefs = null {
    themeMode = ThemeMode.system;
    textSize = defaultTextSize;
    hifzDefault = false;
    modelTier = ModelTier.lite;
    reciterId = defaultReciterId;
    pronunciation = Pronunciation.off;
    developer = false;
  }

  void setThemeMode(ThemeMode m) {
    themeMode = m;
    _prefs?.setString('theme', m.name);
    notifyListeners();
  }

  void setTextSize(double v) {
    textSize = v.clamp(minTextSize, maxTextSize);
    _prefs?.setDouble('textSize', textSize);
    notifyListeners();
  }

  void setHifzDefault(bool v) {
    hifzDefault = v;
    _prefs?.setBool('hifzDefault', v);
    notifyListeners();
  }

  void setModelTier(ModelTier t) {
    modelTier = t;
    _prefs?.setString('tier', t.name);
    notifyListeners();
  }

  void setPronunciation(Pronunciation p) {
    pronunciation = p;
    _prefs?.setString('pronunciation', p.name);
    notifyListeners();
  }

  void setDeveloper(bool v) {
    developer = v;
    _prefs?.setBool('developer', v);
    notifyListeners();
  }

  void setReciter(String id) {
    reciterId = reciterById(id).id;
    _prefs?.setString('reciter', reciterId);
    notifyListeners();
  }

  /// Remembers the place.
  void remember(int surah, int ayah) {
    if (last.value?.surah == surah && last.value?.ayah == ayah) return;
    last.value = LastPosition(surah, ayah);
    _prefs?.setInt('lastSurah', surah);
    _prefs?.setInt('lastAyah', ayah);
  }
}

/// A word reference's ayah, for [AppSettings.remember].
extension WordRefPlace on WordRef {
  LastPosition get place => LastPosition(surah, ayah);
}

/// What every screen needs: the engine, the text and the settings.
class AppScope extends InheritedWidget {
  const AppScope({
    super.key,
    required this.engine,
    required this.quran,
    required this.settings,
    this.ayahPlayer,
    required super.child,
  });

  final RecitationEngine engine;
  final QuranData quran;
  final AppSettings settings;

  /// Makes the player for listening to ayahs; null for the real one (EveryAyah and just_audio). Tests pass a fake.
  final AyahPlayer Function()? ayahPlayer;

  static AppScope of(BuildContext context) => context.dependOnInheritedWidgetOfExactType<AppScope>()!;

  @override
  bool updateShouldNotify(AppScope old) => old.engine != engine || old.quran != quran || old.settings != settings;
}
