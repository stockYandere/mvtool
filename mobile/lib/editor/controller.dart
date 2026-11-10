// Editor state: the project from the engine, selection, playhead and playback,
// autosave. Widgets listen to it and send edits through [run].

import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:math' as math;

import 'package:flutter/scheduler.dart';
import 'package:flutter/widgets.dart';

import '../engine.dart';
import '../model.dart';
import '../platform.dart';

enum Sel { none, scene, range, audio, overlay, lyric }

class EditorController extends ChangeNotifier {
  EditorController(this.engine, this.dir, this.project);

  final Engine engine;

  /// Folder of this project (project.mvproj + meta.json).
  final Directory dir;
  Json project;
  bool canUndo = false;
  bool canRedo = false;

  /// Playhead in ms. Changes many times a second, so it has its own notifier.
  final playhead = ValueNotifier<int>(0);
  bool playing = false;
  Ticker? _ticker;
  int _playFrom = 0;
  bool _musicOn = false;
  int _musicPart = -1;

  Sel sel = Sel.none;
  int? scene;
  int? cell;
  int? overlay;
  int? lyric;

  /// Long-press-and-drag selection of consecutive scenes: where it started and
  /// where the finger is now (either order).
  int _rangeAnchor = 0;
  int _rangeEnd = 0;

  /// Waveform: loudness 0 – 255 per [peakMs].
  List<int> peaks = const [];
  int peakMs = 50;
  String? _loadedMusic;

  Timer? _saveTimer;
  String? busy;

  String get name => (_meta['name'] as String?) ?? '새 프로젝트';
  Json _meta = {};

  /// How far playback goes: the photos, or the music when it is longer (so a
  /// project with only music still plays, e.g. to time lyrics).
  int get total => math.max(project.totalMs, project.audioRange()?.$2 ?? 0);

  static Future<EditorController> open(Engine engine, Directory dir) async {
    final file = File('${dir.path}/project.mvproj');
    final reply = file.existsSync() ? await engine.call('open', {'path': file.path}) : await engine.call('get');
    final c = EditorController(engine, dir, reply['project'] as Json);
    final meta = File('${dir.path}/meta.json');
    if (meta.existsSync()) {
      try {
        c._meta = jsonDecode(meta.readAsStringSync()) as Json;
      } catch (_) {
        // A damaged meta.json (name, tray switch…) must not keep the project from opening.
      }
    }
    await c._afterAudioChange();
    return c;
  }

  /// Sends an edit to the engine. Returns its `result`, or throws [EngineError].
  Future<Object?> run(String op, [Map<String, Object?> args = const {}]) async {
    final reply = await engine.call(op, args);
    final p = reply['project'];
    if (p is Json) {
      final hadAudio = project.audioMedia()?['path'];
      project = p;
      if (reply.containsKey('can_undo')) {
        canUndo = reply['can_undo'] as bool;
        canRedo = reply['can_redo'] as bool;
      } else if (args['history'] != false) {
        canUndo = true;
        canRedo = false;
      }
      _fixSelection();
      traySelection = traySelection.where(tray.contains).toList();
      if (playhead.value > total) playhead.value = total;
      _scheduleSave();
      notifyListeners();
      if (project.audioMedia()?['path'] != hadAudio) await _afterAudioChange();
    }
    return reply['result'];
  }

  /// Runs [op] and shows its error instead of throwing.
  Future<Object?> tryRun(String op, [Map<String, Object?> args = const {}, void Function(String)? onError]) async {
    try {
      return await run(op, args);
    } on EngineError catch (e) {
      onError?.call(e.message);
      return null;
    }
  }

  /// Marks the start of a continuous edit (slider, drag): one undo step for all of it.
  Future<void> checkpoint() async {
    await engine.call('checkpoint');
    canUndo = true;
    canRedo = false;
  }

  Future<void> undo() => run('undo');
  Future<void> redo() => run('redo');

  void setBusy(String? text) {
    busy = text;
    notifyListeners();
  }

  void _fixSelection() {
    final n = project.scenes.length;
    if (scene != null && scene! >= n) scene = n == 0 ? null : n - 1;
    if (sel == Sel.scene && scene == null) sel = Sel.none;
    if (sel == Sel.range) {
      _rangeAnchor = _rangeAnchor.clamp(0, n - 1);
      _rangeEnd = _rangeEnd.clamp(0, n - 1);
      if (n == 0) sel = Sel.none;
    }
    if (sel == Sel.audio && project.audio == null) sel = Sel.none;
    if (sel == Sel.overlay && project.overlayById(overlay) == null) sel = Sel.none;
    if (sel == Sel.lyric && (lyric == null || lyric! >= project.lyrics.length)) sel = Sel.none;
  }

  void select(Sel what, {int? scene, int? cell, int? overlay, int? lyric}) {
    sel = what;
    if (scene != null) this.scene = scene;
    this.cell = cell;
    if (overlay != null) this.overlay = overlay;
    if (lyric != null) this.lyric = lyric;
    notifyListeners();
  }

  void deselect() => select(Sel.none);

  /// Selects scenes [anchor] through [end] (inclusive, either order).
  void selectRange(int anchor, int end) {
    sel = Sel.range;
    _rangeAnchor = anchor;
    _rangeEnd = end;
    cell = null;
    notifyListeners();
  }

  /// The selected scenes as (first, last), inclusive.
  (int, int)? get range {
    if (sel != Sel.range) return null;
    final (a, b) = (_rangeAnchor, _rangeEnd);
    return a <= b ? (a, b) : (b, a);
  }

  Json? get selectedScene => sel == Sel.scene && scene != null && scene! < project.scenes.length ? project.scenes[scene!] : null;
  Json? get selectedOverlay => sel == Sel.overlay ? project.overlayById(overlay) : null;

  // ---- playback ----

  void seek(int ms) {
    playhead.value = ms.clamp(0, total);
    if (playing) _restartMusic();
  }

  void togglePlay(TickerProvider vsync) => playing ? pause() : play(vsync);

  void play(TickerProvider vsync) {
    if (total == 0) return;
    if (playhead.value >= total - 50) playhead.value = 0;
    playing = true;
    _playFrom = playhead.value;
    _ticker?.dispose();
    _ticker = vsync.createTicker((elapsed) {
      final t = _playFrom + elapsed.inMilliseconds;
      if (t >= total) {
        playhead.value = total;
        pause();
        return;
      }
      playhead.value = t;
      _syncMusic(t);
    })..start();
    _restartMusic();
    notifyListeners();
  }

  void pause() {
    playing = false;
    _ticker?.dispose();
    _ticker = null;
    _musicOn = false;
    Native.playerPause();
    notifyListeners();
  }

  void _restartMusic() {
    _musicOn = false;
    Native.playerPause();
    if (playing) {
      _playFrom = playhead.value;
      _ticker?.stop();
      _ticker?.start();
      _syncMusic(playhead.value);
    }
  }

  /// Starts or stops the music as the playhead enters or leaves it, and jumps
  /// over parts that were cut out.
  void _syncMusic(int t) {
    final a = project.audio;
    final at = project.audioSourceAt(t);
    if (a == null) return;
    if (at != null && (!_musicOn || at.$1 != _musicPart)) {
      _musicOn = true;
      _musicPart = at.$1;
      Native.playerPlay(at.$2, (a['volume'] as num).toDouble());
    } else if (at == null && _musicOn) {
      _musicOn = false;
      Native.playerPause();
    }
  }

  /// Selected music part (tap on the music track), for cutting.
  int audioPart = 0;

  Future<void> _afterAudioChange() async {
    final m = project.audioMedia();
    final path = m?['path'] as String?;
    if (path == _loadedMusic) return;
    _loadedMusic = path;
    peaks = const [];
    if (path == null) {
      await Native.playerRelease();
      notifyListeners();
      return;
    }
    try {
      await Native.playerLoad(path);
    } catch (_) {
      // Preview without sound; the export still decodes the file itself.
    }
    try {
      final info = await engine.call('audio_info');
      peaks = ((info['peaks'] as List?) ?? const []).cast<int>();
      peakMs = (info['bucket_ms'] as int?) ?? 50;
    } on EngineError {
      peaks = const [];
    }
    notifyListeners();
  }

  /// Lyrics just arrived: a project without photos gets one empty slot per line,
  /// which photos then drop into. Returns the number of slots.
  Future<int> lyricSlots() async {
    if (project.lyrics.isEmpty || project.scenes.any((s) => !isEmptyScene(s))) return 0;
    final n = await tryRun('lyric_slots');
    return n is int ? n : 0;
  }

  /// One line telling what can be done right now.
  String get hint {
    final empty = project.scenes.where(isEmptyScene).length;
    switch (sel) {
      case Sel.scene:
        return selectedScene != null && isEmptyScene(selectedScene!) ? '빈 곳 · [사진 넣기]로 채우거나 [빈 곳 없애기]' : '흰 손잡이를 끌면 옆 사진과 길이를 나눠요 · 미리보기에서 끌어 위치 조정';
      case Sel.range:
        return simple ? '선택한 구간의 길이를 맞추거나 지워요' : '선택한 구간에만 배치·순서·길이·효과를 적용해요';
      case Sel.audio:
        return simple ? '양 끝을 끌어 자르기 · 가운데를 끌어 시작 위치 옮기기' : '양 끝을 끌어 자르기 · 재생선에서 [분할] 후 [구간 삭제]';
      case Sel.lyric:
        return '양 끝을 끌어 가사 시간 조정 · 가운데를 눌러 수정';
      case Sel.overlay:
        return simple ? '글자·스티커는 미리보기에서 옮기기·크기만 돼요 · [간단]을 끄면 모든 도구' : '미리보기에서 끌어 옮기고 두 손가락으로 크기·회전';
      case Sel.none:
        if (project.scenes.isEmpty && project.audio == null) return '사진이나 음악부터 넣으세요 · 가사(SRT)를 먼저 넣어도 돼요';
        if (empty > 0) return '빈 곳 $empty개 · [사진]으로 고르면 차례로 들어가요 · 빈 곳을 눌러 따로 넣기';
        return '장면을 꾹 눌러 끌면 여러 개 선택 · 두 손가락으로 타임라인 확대';
    }
  }

  // ---- photo tray ----

  /// Photos in no cell, in arrival order (kept by the engine, saved in the project).
  List<int> get tray => ((project['photo_tray'] as List?) ?? const []).cast<int>();

  /// Tray photos chosen together (long-press and drag in the tray), in order.
  List<int> traySelection = const [];

  void selectTray(List<int> ids) {
    traySelection = ids;
    notifyListeners();
  }

  /// The tray under the preview is shown; remembered per project.
  bool get trayVisible => (_meta['tray'] as bool?) ?? true;

  void toggleTray() {
    _meta['tray'] = !trayVisible;
    _writeMeta();
    notifyListeners();
  }

  // ---- simple mode ----

  /// Simple mode (like MV Pocket): the tool bar shows only the everyday tools and
  /// the text/sticker track is hidden. Nothing in the project changes; effects
  /// made in full mode still play and export. Remembered per project.
  bool get simple => (_meta['simple'] as bool?) ?? false;

  void toggleSimple() {
    _meta['simple'] = !simple;
    _writeMeta();
    if (simple && sel == Sel.overlay) sel = Sel.none;
    notifyListeners();
  }

  /// The preview's frame, so a dragged tray photo can find the cell under the finger.
  final previewKey = GlobalKey();

  /// (scene, cell) under a tray photo being dragged.
  final dropTarget = ValueNotifier<(int, int)?>(null);

  /// The cut (insert position) on the timeline under a dragged tray photo.
  final timelineDrop = ValueNotifier<int?>(null);

  /// Moving the subtitles by dragging them in the preview.
  bool captionEdit = false;

  void editCaption(bool on) {
    captionEdit = on;
    if (on) pause();
    notifyListeners();
  }

  /// Set by the timeline: zoom so the whole video fits.
  VoidCallback? fitTimeline;

  /// Set by the timeline: the cut under a screen position, or null when outside it.
  int? Function(Offset global)? timelineCutAt;

  /// Where a tray photo dropped at [global] would go as a new scene: a cut on the
  /// timeline, or the first scene when dropped on the preview of an empty project.
  int? dropCutAt(Offset global) {
    final cut = timelineCutAt?.call(global);
    if (cut != null) return cut;
    final box = previewKey.currentContext?.findRenderObject() as RenderBox?;
    if (project.scenes.isEmpty && box != null && box.hasSize && (Offset.zero & box.size).contains(box.globalToLocal(global))) return 0;
    return null;
  }

  /// The cell of the scene shown at the playhead under a screen position.
  (int, int)? cellAt(Offset global) {
    final box = previewKey.currentContext?.findRenderObject() as RenderBox?;
    if (box == null || !box.hasSize) return null;
    final local = box.globalToLocal(global);
    if (!(Offset.zero & box.size).contains(local)) return null;
    final i = project.sceneAt(playhead.value);
    if (i == null) return null;
    final scene = project.scenes[i];
    final rects = templateRects(scene['template'] as String, (scene['ratio'] as num?)?.toDouble() ?? 0.5);
    final (x, y) = (local.dx / box.size.width, local.dy / box.size.height);
    for (var k = 0; k < rects.length; k++) {
      final r = rects[k];
      if (x >= r[0] && x <= r[0] + r[2] && y >= r[1] && y <= r[1] + r[3]) return (i, k);
    }
    return null;
  }

  // ---- saving ----

  void _scheduleSave() {
    _saveTimer?.cancel();
    _saveTimer = Timer(const Duration(milliseconds: 800), save);
  }

  Future<void> save() async {
    _saveTimer?.cancel();
    _saveTimer = null;
    await engine.call('save', {'path': '${dir.path}/project.mvproj'});
    _meta['updated'] = DateTime.now().millisecondsSinceEpoch;
    _meta['scenes'] = project.scenes.length;
    _meta['duration_ms'] = total;
    _meta['thumb'] = project.scenes.isEmpty ? null : project.scenePicture(project.scenes.first);
    _meta['aspect'] = [project.width, project.height];
    _writeMeta();
  }

  /// Written beside and renamed, so a crash never leaves half a file.
  void _writeMeta() {
    final tmp = File('${dir.path}/meta.json.tmp')..writeAsStringSync(jsonEncode(_meta));
    tmp.renameSync('${dir.path}/meta.json');
  }

  Future<void> rename(String name) async {
    _meta['name'] = name;
    await save();
    notifyListeners();
  }

  @override
  void dispose() {
    _ticker?.dispose();
    _saveTimer?.cancel();
    Native.playerRelease();
    playhead.dispose();
    dropTarget.dispose();
    timelineDrop.dispose();
    super.dispose();
  }
}
