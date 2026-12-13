import 'dart:convert';

import 'package:flutter/services.dart';

/// The script the pronunciation under each word is written in.
enum Pronunciation {
  off('Off'),
  english('English'),
  bangla('বাংলা');

  const Pronunciation(this.label);
  final String label;
}

/// How every word of the Quran is said, in Latin or Bangla letters, word for word with [QuranData]'s text.
///
/// Built by `tools/make-pronunciation.py` from the phonemes of upstream's reference: the sounds of a connected
/// recitation that stops at the end of each ayah. Loaded only when the reader asks for it.
class PronunciationText {
  PronunciationText._(this._text);

  final List<List<List<String>>> _text;

  static final _loaded = <Pronunciation, PronunciationText>{};

  /// What [load] has already read, for building without a wait.
  static PronunciationText? ready(Pronunciation p) => _loaded[p];

  /// Reads the text for [p]; null for [Pronunciation.off].
  static Future<PronunciationText?> load(Pronunciation p) async {
    if (p == Pronunciation.off) return null;
    final done = _loaded[p];
    if (done != null) return done;
    final json = jsonDecode(await rootBundle.loadString('assets/quran/pronunciation-${p.name}.json')) as Map;
    return _loaded[p] ??= PronunciationText._([
      for (final surah in json['s'] as List) [for (final ayah in surah as List) (ayah as String).split(' ')],
    ]);
  }

  /// The words of an ayah, as many as [QuranData.ayahWords] has.
  List<String> ayahWords(int surah, int ayah) => _text[surah - 1][ayah - 1];

  String word(int surah, int ayah, int word) => _text[surah - 1][ayah - 1][word - 1];
}
