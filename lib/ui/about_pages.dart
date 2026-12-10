import 'package:material_ui/material_ui.dart';
import 'package:waiya/theme/theme.dart';
import 'package:waiya/widgets/logo.dart';

class _Credit {
  const _Credit(this.title, this.license, this.body);
  final String title;
  final String license;
  final String body;
}

const _credits = [
  _Credit(
    'Quran text',
    'Tanzil Project',
    'The Uthmani text of the Quran is from Tanzil (tanzil.net), reproduced verbatim, with attribution, as its '
        'terms of use require. The text is not to be altered.',
  ),
  _Credit(
    'Recitation engine',
    'Tilawa by yazinsai · MIT',
    'Waiya follows your recitation with a Rust port of the Tilawa engine (@tilawa/core, github.com/yazinsai/tilawa), '
        'Copyright (c) 2026 yazinsai, under the MIT License.',
  ),
  _Credit(
    'Ayah recitations',
    'EveryAyah.com',
    'The recitations you can listen to are from EveryAyah.com, by the reciters named in Settings. Each ayah is '
        'downloaded from EveryAyah the first time you play it and kept on your phone; none is part of the app.',
  ),
  _Credit(
    'ONNX Runtime',
    'Microsoft · MIT',
    'The listening model runs on ONNX Runtime, Copyright (c) Microsoft Corporation, under the MIT License.',
  ),
  _Credit(
    'Fonts',
    'SIL Open Font License 1.1',
    'The Quran text is set in Amiri Quran and the Arabic labels in Amiri, by the Amiri Project Authors '
        '(github.com/aliftype/amiri).',
  ),
  _Credit(
    'Listening model',
    'Tilawa v3 · CC BY 4.0',
    'The listening model (tilawa-v3-lite-c16-l256-int8 and tilawa-v3-full-c16-l256-int8) is by the Tilawa project '
        '(yazinsai), released under the Creative Commons Attribution 4.0 licence, and downloaded from tilawa.dev on '
        'first launch. It was trained on tarteel-ai/tlog (Tarteel, CC BY 4.0); Salama1429/tarteel-ai-everyayah-Quran, '
        'azizbekphd/ikhlas_recitations, obadx/muaalem-annotated-v3, obadx/qdat and sobolev210/quran-recitation-errors '
        '(MIT); fawazahmed0/quran-audio (CC0 1.0); rabah2026/Quran-Ayah-Corpus and zaibihassan/Quranic-Recitation-Data '
        '(Apache 2.0); and recordings contributed with consent. The architecture follows k2-fsa icefall (Apache 2.0).',
  ),
];

class CreditsPage extends StatelessWidget {
  const CreditsPage({super.key});

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final wc = context.wc;
    return Scaffold(
      appBar: AppBar(title: const Text('Credits')),
      body: ListView(
        padding: const EdgeInsets.fromLTRB(20, 8, 20, 40),
        children: [
          Text('Waiya stands on the work of others. Thank you.', style: theme.textTheme.bodyLarge),
          const SizedBox(height: 18),
          for (final c in _credits)
            Card(
              margin: const EdgeInsets.only(bottom: 12),
              child: Padding(
                padding: const EdgeInsets.all(18),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(c.title, style: theme.textTheme.titleMedium?.copyWith(fontWeight: FontWeight.w700)),
                    const SizedBox(height: 2),
                    Text(
                      c.license,
                      style: theme.textTheme.labelMedium?.copyWith(color: wc.gold, fontWeight: FontWeight.w700),
                    ),
                    const SizedBox(height: 8),
                    Text(c.body, style: theme.textTheme.bodyMedium?.copyWith(height: 1.45)),
                  ],
                ),
              ),
            ),
        ],
      ),
    );
  }
}

class AboutPage extends StatelessWidget {
  const AboutPage({super.key});

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final wc = context.wc;
    return Scaffold(
      appBar: AppBar(title: const Text('About')),
      body: ListView(
        padding: const EdgeInsets.fromLTRB(28, 24, 28, 40),
        children: [
          Center(
            child: Container(
              width: 150,
              height: 150,
              decoration: BoxDecoration(
                borderRadius: BorderRadius.circular(36),
                gradient: Brand.tealGradient,
                boxShadow: [
                  BoxShadow(color: Brand.teal900.withValues(alpha: 0.4), blurRadius: 30, offset: const Offset(0, 12)),
                ],
              ),
              child: const Center(child: WaiyaLogo(size: 110)),
            ),
          ),
          const SizedBox(height: 22),
          Center(
            child: Text(
              'واعية',
              style: TextStyle(fontFamily: arabicFont, fontSize: 40, fontWeight: FontWeight.w700, color: wc.gold),
            ),
          ),
          Center(
            child: Text('Waiya', style: theme.textTheme.titleLarge?.copyWith(fontWeight: FontWeight.w700)),
          ),
          Center(child: Text('Version 1.0.0', style: theme.textTheme.bodySmall)),
          const SizedBox(height: 24),
          Text(
            'Waiya is a hifz companion. It listens to your recitation, follows you word by word through the Quran, '
            'and flags the mistakes a teacher would: a wrong word, a missed word, a skipped passage.',
            style: theme.textTheme.bodyLarge?.copyWith(height: 1.5),
          ),
          const SizedBox(height: 14),
          Text(
            'The name comes from أُذُنٌ وَاعِيَةٌ (69:12), "an ear that retains".',
            style: theme.textTheme.bodyMedium?.copyWith(height: 1.5),
          ),
          const SizedBox(height: 14),
          Text(
            'It works offline. Your audio is processed on this phone and never leaves it. There are no accounts, '
            'no analytics and no ads.',
            style: theme.textTheme.bodyMedium?.copyWith(height: 1.5),
          ),
        ],
      ),
    );
  }
}
