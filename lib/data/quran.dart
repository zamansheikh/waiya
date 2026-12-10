import 'dart:convert';

import 'package:flutter/services.dart';
import 'package:waiya/engine/recitation.dart';

enum RevelationPlace { meccan, medinan }

class Surah {
  const Surah({
    required this.number,
    required this.arabic,
    required this.transliteration,
    required this.english,
    required this.ayahCount,
    required this.place,
  });

  final int number;
  final String arabic;
  final String transliteration;
  final String english;
  final int ayahCount;
  final RevelationPlace place;

  /// At-Tawbah has no basmala; Al-Fatiha's first ayah is the basmala itself.
  bool get hasSeparateBasmala => number != 1 && number != 9;

  String get placeLabel => place == RevelationPlace.meccan ? 'Meccan' : 'Medinan';
}

class JuzStart {
  const JuzStart(this.juz, this.surah, this.ayah);
  final int juz;
  final int surah;
  final int ayah;
}

/// The Quran text and surah list, loaded from `assets/quran/`. Word indices equal ref-v3's `w` lists (from 1 in
/// [WordRef]).
class QuranData {
  QuranData._(this.surahs, this.juz, this._text);

  final List<Surah> surahs;
  final List<JuzStart> juz;
  final List<List<List<String>>> _text;

  static QuranData? _instance;

  /// Loads (and caches, for the default bundle) the Quran.
  static Future<QuranData> load([AssetBundle? bundle]) async {
    if (_instance != null && bundle == null) return _instance!;
    final b = bundle ?? rootBundle;
    final q = jsonDecode(await b.loadString('assets/quran/quran.json')) as Map<String, dynamic>;
    final s = jsonDecode(await b.loadString('assets/quran/surahs.json')) as Map<String, dynamic>;
    final text = <List<List<String>>>[
      for (final surah in q['s'] as List) [for (final ayah in surah as List) (ayah as String).split(' ')],
    ];
    final surahs = [
      for (final m in s['surahs'] as List)
        Surah(
          number: m['n'] as int,
          arabic: m['ar'] as String,
          transliteration: m['tr'] as String,
          english: m['en'] as String,
          ayahCount: m['ayahs'] as int,
          place: m['place'] == 'Meccan' ? RevelationPlace.meccan : RevelationPlace.medinan,
        ),
    ];
    final juz = [for (final m in s['juz'] as List) JuzStart(m['juz'] as int, m['surah'] as int, m['ayah'] as int)];
    final data = QuranData._(surahs, juz, text);
    if (bundle == null) _instance = data;
    return data;
  }

  /// Words of every ayah of [surah] (1-based).
  List<List<String>> ayahs(int surah) => _text[surah - 1];

  List<String> ayahWords(int surah, int ayah) => _text[surah - 1][ayah - 1];

  String word(WordRef r) => _text[r.surah - 1][r.ayah - 1][r.word - 1];

  int get ayahTotal => _text.fold(0, (a, s) => a + s.length);

  Surah surah(int number) => surahs[number - 1];
}

const _arabicIndic = '٠١٢٣٤٥٦٧٨٩';

/// 12 -> ١٢
String arabicDigits(int n) => '$n'.split('').map((c) => _arabicIndic[int.parse(c)]).join();

/// Folds Arabic diacritics and letter variants, and Latin case, apostrophes and hyphens, for searching.
String foldForSearch(String s) {
  var t = s.toLowerCase();
  t = t.replaceAll(RegExp('[ً-ٰٟۖ-ۭـ]'), '');
  t = t.replaceAll(RegExp('[أإآٱ]'), 'ا').replaceAll('ى', 'ي').replaceAll('ة', 'ه');
  t = t.replaceAll(RegExp("['’`\\-\\s]"), '');
  return t;
}

List<Surah> searchSurahs(List<Surah> all, String query) {
  final q = foldForSearch(query);
  if (q.isEmpty) return all;
  final number = int.tryParse(query.trim());
  return [
    for (final s in all)
      if ((number != null && s.number == number) ||
          foldForSearch(s.arabic).contains(q) ||
          foldForSearch(s.transliteration).contains(q) ||
          foldForSearch(s.english).contains(q))
        s,
  ];
}
