import 'package:flutter_test/flutter_test.dart';
import 'package:waiya/data/quran.dart';
import 'package:waiya/engine/recitation.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  test('the Quran asset has every ayah, with ref-v3 word counts', () async {
    final q = await QuranData.load();
    expect(q.ayahTotal, 6236);
    expect(q.surahs, hasLength(114));
    expect(q.ayahWords(1, 1), hasLength(4)); // the basmala is the first ayah of Al-Fatiha
    expect(q.ayahWords(2, 255), hasLength(50)); // Ayat al-Kursi, as counted in ref-v3
    expect(q.word(const WordRef(1, 1, 1)), 'بِسْمِ');
    for (final s in q.surahs) {
      expect(q.ayahs(s.number), hasLength(s.ayahCount), reason: 'surah ${s.number}');
    }
  });

  test('surah metadata is right', () async {
    final q = await QuranData.load();
    expect(q.surahs.fold<int>(0, (a, s) => a + s.ayahCount), 6236);
    expect(q.surah(1).ayahCount, 7);
    expect(q.surah(1).place, RevelationPlace.meccan);
    expect(q.surah(2).place, RevelationPlace.medinan);
    expect(q.surah(2).ayahCount, 286);
    expect(q.surah(9).hasSeparateBasmala, isFalse);
    expect(q.surah(1).hasSeparateBasmala, isFalse);
    expect(q.surah(114).transliteration, 'An-Nas');
    expect(q.juz, hasLength(30));
    expect((q.juz[1].surah, q.juz[1].ayah), (2, 142));
    expect((q.juz[29].surah, q.juz[29].ayah), (78, 1));
    expect(q.surahs.where((s) => s.place == RevelationPlace.medinan), hasLength(28));
  });

  test('search folds Arabic and Latin spellings', () async {
    final q = await QuranData.load();
    List<int> find(String s) => searchSurahs(q.surahs, s).map((e) => e.number).toList();
    expect(find('baqara'), [2]);
    expect(find('al-baqarah'), [2]);
    expect(find('البقرة'), [2]);
    expect(find('الفاتحه'), [1]);
    expect(find('cow'), [2]);
    expect(find('36'), [36]);
    expect(find('ikhlas'), [112]);
    expect(find('zzz'), isEmpty);
    expect(find(''), hasLength(114));
  });

  test('Arabic-Indic digits', () {
    expect(arabicDigits(255), '٢٥٥');
  });
}
