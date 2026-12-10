# Play Console forms

Suggested answers for the forms Play Console asks for besides the listing. Checked against the 1.0.0 build (version code 1) on 10 December 2026; check again against the build you submit.

## Data safety

| Question | Answer |
|---|---|
| Does your app collect or share any of the required user data types? | No |
| Is all user data encrypted in transit? | Not applicable, none is collected (the downloads use HTTPS) |
| Do you provide a way to request data deletion? | Not applicable, none is collected |

Why No: the microphone audio is processed on the device as it is heard, and is never stored or sent (Play does not count on-device processing as collection). The app's only network use is downloading files: the model and reference from tilawa.dev, and, when the user listens to an ayah, that ayah's recitation from everyayah.com. No user data goes with those requests. There is no analytics or crash reporting SDK. The places in the code: `lib/engine/rust_engine.dart` (microphone), `rust/src/api/models.rs` (model download) and `lib/engine/ayah_audio.dart` (recitations); no other address appears in the code.

## Content rating questionnaire

Category: Reference, News, or Educational. Answer No to every question about violence, sexual content, language, controlled substances, gambling, and user interaction or sharing. Expected rating: Everyone, or PEGI 3.

One Yes: **Online Content** ("content that isn't part of the initial app download, but can be accessed from the app"). The ayah recitations the user listens to are streamed from EveryAyah, like songs in a music app. It is a fixed, curated source of Quran recitation audio: no user-generated content, no AI-generated content, nothing that changes the rating. (The downloaded listening model is not content the user sees.)

## Target audience and content

Age groups: 13 and over. Many children memorize the Quran, but choosing an age group under 13 puts the app under the Families policy, with its own review and requirements. The app collects nothing, so it could qualify later; for a first release, 13 and over is the simpler path. The privacy policy says the app is not directed at children under 13.

Appeals to children: No. (The app has no characters, games or child-oriented design.)

## Ads

Contains ads: No.

## Advertising ID

Does your app use an advertising ID: No. The merged manifest of the 1.0.0 release build has no `com.google.android.gms.permission.AD_ID`.

## App access

All functionality is available without special access. No login. Note for reviewers, if asked: the first launch downloads the listening model (about 33 MB with the reference), which needs an internet connection. The main feature needs someone reciting the Quran aloud: tap Recite and recite any surah, for example Al-Fatiha.

## Permissions

Manifest permissions: `RECORD_AUDIO`, `INTERNET`, `ACCESS_NETWORK_STATE`. None of these needs a Play declaration form. The microphone is asked for at run time, the first time the user taps Recite.

## Government, financial, health and news declarations

None apply. Answer No to each.
