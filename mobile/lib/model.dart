// Read helpers over the project JSON the engine returns, and Korean labels
// for its enums (the same names as the desktop editor).

import 'dart:math' as math;

typedef Json = Map<String, dynamic>;

const templates = <String, String>{
  'Single': '1칸',
  'Columns2': '2칸 좌우',
  'Rows2': '2칸 위아래',
  'Columns3': '3칸 좌우',
  'Rows3': '3칸 위아래',
  'BigLeft3': '큰 왼쪽 + 2',
  'BigTop3': '큰 위 + 2',
  'Grid4': '4칸',
  'Grid6': '6칸',
};

const templateCells = <String, int>{'Single': 1, 'Columns2': 2, 'Rows2': 2, 'Columns3': 3, 'Rows3': 3, 'BigLeft3': 3, 'BigTop3': 3, 'Grid4': 4, 'Grid6': 6};

/// Normalized cell rectangles `[x, y, w, h]` of a template (divider at [ratio]).
List<List<double>> templateRects(String t, [double ratio = 0.5]) {
  final r = ratio.clamp(0.1, 0.9);
  const third = 1 / 3;
  switch (t) {
    case 'Columns2':
      return [
        [0, 0, r, 1],
        [r, 0, 1 - r, 1],
      ];
    case 'Rows2':
      return [
        [0, 0, 1, r],
        [0, r, 1, 1 - r],
      ];
    case 'Columns3':
      return [
        for (var i = 0; i < 3; i++) [i * third, 0, third, 1],
      ];
    case 'Rows3':
      return [
        for (var i = 0; i < 3; i++) [0, i * third, 1, third],
      ];
    case 'BigLeft3':
      return [
        [0, 0, 0.6, 1],
        [0.6, 0, 0.4, 0.5],
        [0.6, 0.5, 0.4, 0.5],
      ];
    case 'BigTop3':
      return [
        [0, 0, 1, 0.6],
        [0, 0.6, 0.5, 0.4],
        [0.5, 0.6, 0.5, 0.4],
      ];
    case 'Grid4':
      return [
        [0, 0, r, 0.5],
        [r, 0, 1 - r, 0.5],
        [0, 0.5, r, 0.5],
        [r, 0.5, 1 - r, 0.5],
      ];
    case 'Grid6':
      return [
        for (var i = 0; i < 6; i++) [(i % 3) * third, (i ~/ 3) * 0.5, third, 0.5],
      ];
    default:
      return [
        [0, 0, 1, 1],
      ];
  }
}

const motions = <String, String>{
  'None': '없음',
  'Auto': '자동',
  'ZoomIn': '확대',
  'ZoomOut': '축소',
  'PanLeft': '왼쪽으로',
  'PanRight': '오른쪽으로',
  'PanUp': '위로',
  'PanDown': '아래로',
};

const transitions = <String, String>{'None': '없음', 'Crossfade': '디졸브', 'FadeBlack': '검은 화면', 'SlideLeft': '왼쪽 밀기', 'SlideUp': '위로 밀기'};

const filters = <String, String>{'None': '원본', 'Mono': '흑백', 'Vintage': '빈티지', 'Warm': '따뜻하게', 'Cool': '차갑게', 'Vivid': '선명하게', 'Faded': '바랜', 'Film': '필름'};

const textAnims = <String, String>{'None': '없음', 'Fade': '서서히', 'Pop': '톡', 'Rise': '떠오르기', 'Typewriter': '타자기'};

const aspects = <(String, int, int)>[('9:16', 1080, 1920), ('16:9', 1920, 1080), ('1:1', 1080, 1080), ('4:5', 1080, 1350), ('3:4', 1080, 1440)];

String formatTime(int ms, {bool tenths = false}) {
  final s = ms ~/ 1000;
  final base = '${(s ~/ 60).toString().padLeft(2, '0')}:${(s % 60).toString().padLeft(2, '0')}';
  return tenths ? '$base.${(ms % 1000) ~/ 100}' : base;
}

String formatSeconds(int ms) => '${(ms / 1000).toStringAsFixed(1)}초';

/// A slot with no photo (left by a removed photo or a lyric line not filled yet).
bool isEmptyScene(Json scene) => ((scene['cells'] as List?) ?? const []).every((c) => (c as Json)['media'] == null);

/// Typed views over the engine's project JSON.
extension ProjectJson on Json {
  Json get settings => this['settings'] as Json;
  int get width => settings['width'] as int;
  int get height => settings['height'] as int;
  List<Json> get scenes => (this['scenes'] as List).cast<Json>();
  List<Json> get media => (this['media'] as List).cast<Json>();
  List<Json> get lyrics => (this['lyrics'] as List).cast<Json>();
  List<Json> get overlays => (this['overlays'] as List).cast<Json>();
  Json? get audio => this['audio'] as Json?;
  Json? get beat => this['beat'] as Json?;
  Json get subtitle => this['subtitle'] as Json;

  int get totalMs => scenes.fold(0, (a, s) => a + (s['duration_ms'] as int));

  int sceneStart(int index) {
    var t = 0;
    for (var i = 0; i < index && i < scenes.length; i++) {
      t += scenes[i]['duration_ms'] as int;
    }
    return t;
  }

  /// Index of the scene playing at [t] (the last one past the end).
  int? sceneAt(int t) {
    var start = 0;
    for (var i = 0; i < scenes.length; i++) {
      final d = scenes[i]['duration_ms'] as int;
      if (t < start + d) return i;
      start += d;
    }
    return scenes.isEmpty ? null : scenes.length - 1;
  }

  Json? mediaById(int? id) {
    if (id == null) return null;
    for (final m in media) {
      if (m['id'] == id) return m;
    }
    return null;
  }

  /// Picture of the first filled cell of a scene, for thumbnails.
  String? scenePicture(Json scene) {
    for (final c in (scene['cells'] as List).cast<Json>()) {
      final m = mediaById(c['media'] as int?);
      if (m != null) return m['path'] as String;
    }
    return null;
  }

  Json? audioMedia() => mediaById(audio?['media'] as int?);

  /// `(start, end)` of the music on the timeline.
  /// The kept stretches of the music file `(start, end)`, in play order (same rule as the engine).
  List<(int, int)> audioParts() {
    final a = audio;
    final m = audioMedia();
    if (a == null || m == null) return const [];
    final duration = (m['duration_ms'] as int?) ?? 0;
    final parts = ((a['parts'] as List?) ?? const []).cast<Json>();
    if (parts.isEmpty) {
      final from = a['source_start_ms'] as int;
      final available = math.max(0, duration - from);
      final length = math.min((a['length_ms'] as int?) ?? available, available);
      return [(from, from + length)];
    }
    return [
      for (final p in parts)
        if (math.min(p['end_ms'] as int, duration) > math.min(p['start_ms'] as int, duration))
          (math.min(p['start_ms'] as int, duration), math.min(p['end_ms'] as int, duration)),
    ];
  }

  /// `(start, end)` of the music on the timeline.
  (int, int)? audioRange() {
    final a = audio;
    if (a == null || audioMedia() == null) return null;
    final start = a['timeline_start_ms'] as int;
    return (start, start + audioParts().fold<int>(0, (n, p) => n + p.$2 - p.$1));
  }

  /// Which music part plays at timeline time [t], and where in the file: `(part, source ms)`.
  (int, int)? audioSourceAt(int t) {
    final r = audioRange();
    if (r == null || t < r.$1 || t >= r.$2) return null;
    var at = r.$1;
    final parts = audioParts();
    for (var i = 0; i < parts.length; i++) {
      final len = parts[i].$2 - parts[i].$1;
      if (t < at + len) return (i, parts[i].$1 + t - at);
      at += len;
    }
    return null;
  }

  /// Timeline time where music part [i] starts.
  int audioPartStart(int i) {
    final r = audioRange();
    if (r == null) return 0;
    final parts = audioParts();
    var at = r.$1;
    for (var k = 0; k < i && k < parts.length; k++) {
      at += parts[k].$2 - parts[k].$1;
    }
    return at;
  }

  Json? overlayById(int? id) {
    for (final o in overlays) {
      if (o['id'] == id) return o;
    }
    return null;
  }
}

/// A deep copy, for editing a piece of the project before sending it back.
Json copyJson(Json j) => _copy(j) as Json;

Object? _copy(Object? v) => switch (v) {
  Map m => {for (final e in m.entries) e.key as String: _copy(e.value)},
  List l => [for (final x in l) _copy(x)],
  _ => v,
};
