import 'package:waiya/engine/fake_engine.dart';
import 'package:waiya/engine/recitation.dart';

/// The one place that picks the engine. The simulated engine drives the screens until the Rust engine's adapter
/// (which implements [RecitationEngine]) replaces it here.
RecitationEngine createEngine() => FakeRecitationEngine();
