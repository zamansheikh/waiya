import 'package:waiya/engine/fake_engine.dart';
import 'package:waiya/engine/recitation.dart';
import 'package:waiya/engine/rust_engine.dart';
import 'package:waiya/state/app_state.dart';

/// Builds with `--dart-define=WAIYA_FAKE_ENGINE=true` use the simulated engine (demos, screenshots, no microphone).
const bool kUseSimulatedEngine = bool.fromEnvironment('WAIYA_FAKE_ENGINE');

/// The one place that picks the engine: the Rust port of the Tilawa engine, with the model tier from settings (a
/// change applies on the next launch).
RecitationEngine createEngine(AppSettings settings) =>
    kUseSimulatedEngine ? FakeRecitationEngine() : RustRecitationEngine(tier: settings.modelTier.name);
