// The bottom tool bar and the sheets behind its buttons.

import 'package:flutter/material.dart';

import '../engine.dart';
import '../model.dart';
import '../platform.dart';
import '../theme.dart';
import 'controller.dart';
import 'font_sheet.dart';
import 'photo_order.dart';
import '../pickers/gallery_page.dart';
import '../pickers/music_page.dart';
import 'lyrics_page.dart';

class ToolItem {
  const ToolItem(this.icon, this.label, this.onTap, {this.enabled = true});
  final IconData icon;
  final String label;
  final VoidCallback onTap;
  final bool enabled;
}

/// Every editing action, shared by the tool bar and other widgets.
class Tools {
  Tools(this.c, this._context);
  final EditorController c;
  final BuildContext Function() _context;

  BuildContext get context => _context();

  void _error(String text) => toast(context, text);

  Future<Object?> _run(String op, [Map<String, Object?> args = const {}]) => c.tryRun(op, args, _error);

  // ---- adding things ----

  /// Where new photos go: the cut nearest the playhead.
  int _insertIndex() {
    final p = c.project;
    final i = p.sceneAt(c.playhead.value);
    if (i == null) return 0;
    final mid = p.sceneStart(i) + (p.scenes[i]['duration_ms'] as int) / 2;
    return c.playhead.value >= mid ? i + 1 : i;
  }

  Future<void> addPhotos() async {
    c.pause();
    if (c.project.lyrics.isNotEmpty) {
      final numbered = await showDialog<bool>(
        context: context,
        builder: (ctx) => SimpleDialog(
          title: const Text('사진 넣기'),
          children: [
            SimpleDialogOption(onPressed: () => Navigator.pop(ctx, true), child: const Text('SRT 번호 지정 · 가사 사진')),
            SimpleDialogOption(onPressed: () => Navigator.pop(ctx, false), child: const Text('일반 추가 · 재생 위치에 삽입')),
            const Padding(padding: EdgeInsets.all(16), child: Text('전주·간주·후주는 타임라인의 빈 곳(＋)을 눌러 넣으세요. 가사 시간은 밀리지 않습니다.')),
          ],
        ),
      );
      if (numbered == null) return;
      if (numbered) return addLyricPhotos();
    }
    if (!context.mounted) return;
    final picked = await pickPhotos(context);
    if (picked.isEmpty) return;
    final paths = [for (final p in picked) p.path];
    final r = await _run('add_images', {'paths': paths, 'at': _insertIndex()});
    if (r is List) {
      c.select(Sel.none);
      c.seek(c.project.sceneStart(r[0] as int));
      if (context.mounted) toast(context, '사진 ${picked.length}장을 넣었습니다');
    }
  }

  Future<void> addLyricPhotos() async {
    final n = c.project.lyrics.length;
    if (n == 0) return;
    c.pause();
    final first = TextEditingController(text: '1');
    final last = TextEditingController(text: '$n');
    final form = GlobalKey<FormState>();
    final route = DialogRoute<(int, int)>(
      context: context,
      builder: (ctx) => AlertDialog(
        title: const Text('SRT 번호로 사진 넣기'),
        content: Form(
          key: form,
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              Text('SRT 1~$n번 · 번호마다 사진 한 장\n가사 없는 시간은 별도 빈 곳으로 남깁니다.'),
              TextFormField(
                controller: first,
                decoration: const InputDecoration(labelText: '시작 번호'),
                keyboardType: TextInputType.number,
                validator: (v) {
                  final x = int.tryParse(v ?? '');
                  return x == null || x < 1 || x > n ? '1~$n 사이 번호' : null;
                },
              ),
              TextFormField(
                controller: last,
                decoration: const InputDecoration(labelText: '끝 번호'),
                keyboardType: TextInputType.number,
                validator: (v) {
                  final x = int.tryParse(v ?? '');
                  return x == null || x < (int.tryParse(first.text) ?? 1) || x > n ? '시작 번호 이상, $n 이하' : null;
                },
              ),
              const SizedBox(height: 12),
              const Text('선택한 사진 순서대로 넣습니다. 해당 가사의 기존 사진은 교체하고, 그 밖의 시간은 유지합니다.'),
            ],
          ),
        ),
        actions: [
          TextButton(onPressed: () => Navigator.pop(ctx), child: const Text('취소')),
          FilledButton(
            onPressed: () {
              if (form.currentState!.validate()) Navigator.pop(ctx, (int.parse(first.text) - 1, int.parse(last.text) - 1));
            },
            child: const Text('사진 선택'),
          ),
        ],
      ),
    );
    final range = await Navigator.of(context).push(route);
    await route.completed;
    first.dispose();
    last.dispose();
    if (range == null || !context.mounted) return;
    if (!context.mounted) return;
    final count = range.$2 - range.$1 + 1;
    final picked = await pickPhotos(context, title: 'SRT ${range.$1 + 1}~${range.$2 + 1}번 · $count장');
    if (picked.isEmpty) return;
    if (picked.length != count) {
      if (context.mounted) toast(context, '$count장이 필요합니다. ${picked.length}장을 선택해 배치하지 않았습니다');
      return;
    }
    final r = await _run('place_lyric_photos', {
      'first': range.$1,
      'last': range.$2,
      'paths': [for (final p in picked) p.path],
    });
    if (r is int) {
      c.deselect();
      c.seek(c.project.lyrics[range.$1]['start_ms'] as int);
      if (context.mounted) toast(context, 'SRT ${range.$1 + 1}~${range.$2 + 1}번에 $r장을 넣었습니다. 빈 곳(＋)에 전주·간주 사진을 넣으세요');
    }
  }

  /// Photos for one empty slot: they share its time, nothing else moves.
  Future<void> fillGap(int scene) async {
    c.pause();
    c.select(Sel.scene, scene: scene);
    final picked = await pickPhotos(context, title: '빈 곳에 넣을 사진');
    if (picked.isEmpty) return;
    final r = await _run('fill_gap', {
      'scene': scene,
      'paths': [for (final p in picked) p.path],
    });
    if (r is List) {
      c.select(Sel.scene, scene: r[0] as int);
      c.seek(c.project.sceneStart(r[0] as int));
    }
  }

  /// Photos for the tray under the preview only; no scenes are made.
  Future<void> addToTray() async {
    c.pause();
    final picked = await pickPhotos(context, title: '사진 줄에 추가');
    if (picked.isEmpty) return;
    await _run('tray_add', {
      'paths': [for (final p in picked) p.path],
    });
    if (context.mounted) toast(context, '사진 ${picked.length}장을 사진 줄에 넣었습니다. 위로 끌어 칸에 넣으세요');
  }

  /// Photos into a scene's cells: the tapped [cell] first, then the empty ones;
  /// extra photos become new scenes of the same layout right after it.
  Future<void> fillCells(int scene, int cell) async {
    if (isEmptyScene(c.project.scenes[scene])) return fillGap(scene);
    c.pause();
    final picked = await pickPhotos(context, title: '칸에 넣을 사진');
    if (picked.isEmpty) return;
    final added = await _run('fill_cells', {
      'scene': scene,
      'cell': cell,
      'paths': [for (final p in picked) p.path],
    });
    c.select(Sel.scene, scene: scene, cell: cell);
    if (added is int && added > 0 && context.mounted) toast(context, '남은 사진은 바로 뒤에 새 장면 $added개로 넣었습니다');
  }

  Future<void> addMusic() async {
    c.pause();
    final f = await pickMusic(context);
    if (f == null) return;
    c.setBusy('음악 분석 중');
    try {
      final r = await c.run('set_audio', {'path': f.path, 'name': f.name});
      final bpm = (r as Json?)?['bpm'];
      if (context.mounted) toast(context, bpm == null ? '음악을 넣었습니다' : '음악을 넣었습니다 · 박자 ${(bpm as num).round()} BPM');
      c.select(Sel.audio);
    } on EngineError catch (e) {
      _error(e.message);
    } finally {
      c.setBusy(null);
    }
  }

  Future<void> addText() async {
    final text = await askText(context, '글자 넣기', '', true);
    if (text == null || text.trim().isEmpty) return;
    final id = await _run('add_text', {'text': text.trim(), 'start': c.playhead.value});
    if (id is int) {
      c.select(Sel.overlay, overlay: id);
      c.seek(c.playhead.value + 400);
    }
  }

  Future<void> addSticker() async {
    c.pause();
    final picked = await pickPhotos(context, multiple: false, title: '스티커 선택');
    if (picked.isEmpty) return;
    final id = await _run('add_sticker', {'path': picked.first.path, 'start': c.playhead.value});
    if (id is int) {
      c.select(Sel.overlay, overlay: id);
      c.seek(c.playhead.value + 300);
    }
  }

  Future<void> openLyrics() async {
    c.pause();
    await Navigator.of(context).push(MaterialPageRoute(builder: (_) => LyricsPage(c: c)));
  }

  // ---- whole project ----

  Future<void> autoSync() async {
    final p = c.project;
    final hasMusic = p.audio != null;
    final bpm = (p.beat?['bpm'] as num?)?.round();
    await showModalBottomSheet<void>(
      context: context,
      builder: (context) => SafeArea(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            const _SheetTitle('자동으로 맞추기'),
            ListTile(
              leading: const Icon(Icons.music_note),
              title: const Text('음악 길이에 맞추기'),
              subtitle: const Text('모든 사진을 같은 길이로 나눠 음악이 끝날 때 영상도 끝납니다'),
              enabled: hasMusic,
              onTap: () {
                Navigator.pop(context);
                _run('fit_audio');
              },
            ),
            ListTile(
              leading: const Icon(Icons.lyrics_outlined),
              title: const Text('SRT 번호로 사진 넣기'),
              subtitle: Text(p.lyrics.isEmpty ? '먼저 [가사]에서 가사를 넣어 주세요' : '시작·끝 번호를 정해 한 장씩 넣습니다 (${p.lyrics.length}줄)'),
              enabled: p.lyrics.isNotEmpty,
              onTap: () async {
                Navigator.pop(context);
                await addLyricPhotos();
              },
            ),
            ListTile(
              leading: const Icon(Icons.graphic_eq),
              title: Text(bpm == null ? '박자에 맞추기' : '박자에 맞추기 · $bpm BPM'),
              subtitle: const Text('정해진 박자 수마다 사진이 바뀝니다'),
              enabled: hasMusic && bpm != null,
            ),
            if (hasMusic && bpm != null)
              Padding(
                padding: const EdgeInsets.fromLTRB(72, 0, 16, 12),
                child: Wrap(
                  spacing: 8,
                  children: [
                    for (final n in [1, 2, 4, 8])
                      ActionChip(
                        label: Text('$n박자'),
                        onPressed: () {
                          Navigator.pop(context);
                          _run('sync_beats', {'per': n});
                        },
                      ),
                  ],
                ),
              ),
            ListTile(
              leading: const Icon(Icons.timer_outlined),
              title: const Text('모든 사진 같은 길이로'),
              onTap: () async {
                Navigator.pop(context);
                final s = await askText(this.context, '사진 한 장 길이 (초)', '2.5');
                final v = double.tryParse(s ?? '');
                if (v != null && v > 0) _run('spread', {'total_ms': (v * 1000 * c.project.scenes.length).round()});
              },
            ),
          ],
        ),
      ),
    );
  }

  Future<void> regroupAll() async {
    final t = await pickTemplate(context, '모든 사진 배치');
    if (t != null) await _run('regroup', {'template': t});
  }

  Future<void> transitionsAll() async {
    final first = c.project.scenes.length > 1 ? c.project.scenes[1]['transition'] as Json : c.project.settings['default_transition'] as Json;
    final t = await pickTransition(context, first, '모든 장면 전환');
    if (t == null) return;
    await _run('set_all_transitions', {'transition': t});
    final s = copyJson(c.project.settings)..['default_transition'] = t;
    await _run('set_settings', {'settings': s, 'history': false});
  }

  Future<void> lookAll() => editLook(context, c, null);

  Future<void> frameSettings() async {
    await showModalBottomSheet<void>(
      context: context,
      builder: (_) => _FrameSheet(c: c),
    );
  }

  // ---- selected scene ----

  int? get _scene => c.sel == Sel.scene ? c.scene : null;

  Future<void> split() async {
    final r = await _run('split', {'t': c.playhead.value});
    if (r is! int) {
      if (context.mounted) toast(context, '장면 시작이나 끝에서는 나눌 수 없습니다');
      return;
    }
    // The new right-hand piece usually wants a different photo: offer it right away.
    c.select(Sel.scene, scene: r, cell: 0);
    if (!context.mounted) return;
    ScaffoldMessenger.of(context)
      ..hideCurrentSnackBar()
      ..showSnackBar(
        SnackBar(
          content: const Text('나눈 뒷부분을 선택했습니다'),
          duration: const Duration(seconds: 5),
          action: SnackBarAction(label: '사진 바꾸기', onPressed: () => fillCells(r, 0)),
        ),
      );
  }

  /// Takes the photo out and leaves an empty slot, so later timing stays; an
  /// empty slot itself is removed (the rest moves up).
  Future<void> deleteScene() async {
    final i = _scene;
    if (i == null) return;
    if (isEmptyScene(c.project.scenes[i])) return pullOut();
    await _run('clear_scenes', {
      'indices': [i],
    });
    if (context.mounted) toast(context, '사진을 빼고 그 자리는 빈 곳으로 남겼습니다. 뒤 시간은 그대로예요');
  }

  /// Removes the scene and moves everything after it up.
  Future<void> pullOut() async {
    final i = _scene;
    if (i == null) return;
    await _run('remove_scenes', {
      'indices': [i],
    });
  }

  Future<void> duplicate() async {
    final i = _scene;
    if (i == null) return;
    final r = await _run('duplicate', {'index': i});
    if (r is int) c.select(Sel.scene, scene: r);
  }

  Future<void> move(int by) async {
    final i = _scene;
    if (i == null) return;
    final to = (i + by).clamp(0, c.project.scenes.length - 1);
    if (to == i) return;
    await _run('move_scene', {'from': i, 'to': to});
    c.select(Sel.scene, scene: to);
    c.seek(c.project.sceneStart(to));
  }

  /// Length taken from (or given to) the next scene, so later scenes keep their time.
  Future<void> duration() async {
    final i = _scene;
    if (i == null) return;
    final p = c.project;
    final ms = p.scenes[i]['duration_ms'] as int;
    final start = p.sceneStart(i);
    final room = i + 1 < p.scenes.length ? ms + (p.scenes[i + 1]['duration_ms'] as int) - 100 : 30000;
    await c.checkpoint();
    if (!context.mounted) return;
    await showSliderSheet(context, i + 1 < p.scenes.length ? '길이 (다음 장면과 나눔)' : '길이', ms / 1000, 0.1, room / 1000, (v) => '${v.toStringAsFixed(1)}초', (v) async {
      await _run('move_cut', {'cut': i + 1, 't': start + (v * 1000).round(), 'history': false});
    }, chips: <double>[1, 1.5, 2, 3, 4, 5].where((x) => x * 1000 <= room).toList());
  }

  Future<void> sceneTemplate() async {
    final i = _scene;
    if (i == null) return;
    final t = await pickTemplate(context, '이 장면 배치');
    if (t == null) return;
    await _run('set_template', {'index': i, 'template': t});
    final cells = (c.project.scenes[i]['cells'] as List).cast<Json>();
    final firstEmpty = List.generate(templateCells[t]!, (k) => k).where((k) => k >= cells.length || cells[k]['media'] == null).firstOrNull;
    if (firstEmpty == null || !context.mounted) return;
    final hasNext = i + 1 < c.project.scenes.length;
    final how = await showModalBottomSheet<String>(
      context: context,
      builder: (context) => SafeArea(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            const _SheetTitle('빈 칸 채우기'),
            ListTile(leading: const Icon(Icons.photo_library_outlined), title: const Text('갤러리에서 사진 고르기'), onTap: () => Navigator.pop(context, 'gallery')),
            if (hasNext)
              ListTile(
                leading: const Icon(Icons.low_priority),
                title: const Text('다음 장면의 사진으로 채우기'),
                subtitle: const Text('뒤 장면들이 앞으로 당겨집니다'),
                onTap: () => Navigator.pop(context, 'next'),
              ),
            ListTile(leading: const Icon(Icons.crop_free), title: const Text('나중에 (미리보기의 + 를 눌러 넣기)'), onTap: () => Navigator.pop(context)),
          ],
        ),
      ),
    );
    if (how == 'gallery') await fillCells(i, firstEmpty);
    if (how == 'next') await _run('fill_from_next', {'index': i});
  }

  Future<void> replacePhoto() async {
    final i = _scene;
    if (i == null) return;
    final picked = await pickPhotos(context, multiple: false, title: '바꿀 사진');
    if (picked.isEmpty) return;
    await _run('set_cell_image', {'scene': i, 'cell': c.cell ?? 0, 'path': picked.first.path});
  }

  Future<void> _editScene(void Function(Json scene) change, {bool history = true}) async {
    final i = _scene;
    if (i == null) return;
    final s = copyJson(c.project.scenes[i]);
    change(s);
    await _run('set_scene', {'index': i, 'scene': s, 'history': history});
  }

  /// The cells a cell-level edit applies to: the tapped one, or all.
  Iterable<Json> _cells(Json scene) {
    final cells = (scene['cells'] as List).cast<Json>();
    final k = c.cell;
    return k != null && k < cells.length ? [cells[k]] : cells;
  }

  Future<void> motion() async {
    final s = c.selectedScene;
    if (s == null) return;
    final current = _cells(s).first['motion'] as String;
    final m = await pickChoice(context, c.cell == null ? '움직임 (모든 칸)' : '움직임 (선택한 칸)', motions, current);
    if (m != null) await _editScene((s) => _cells(s).forEach((cell) => cell['motion'] = m));
  }

  Future<void> fitToggle() => _editScene((s) {
    for (final cell in _cells(s)) {
      cell['fit'] = cell['fit'] == 'Cover' ? 'Contain' : 'Cover';
    }
  });

  Future<void> rotate() => _editScene((s) {
    for (final cell in _cells(s)) {
      cell['rotate'] = ((cell['rotate'] as int) + 1) % 4;
    }
  });

  Future<void> resetFraming() => _editScene((s) {
    for (final cell in _cells(s)) {
      cell['zoom'] = 1.0;
      cell['pan_x'] = 0.0;
      cell['pan_y'] = 0.0;
    }
  });

  Future<void> sceneTransition() async {
    final s = c.selectedScene;
    if (s == null) return;
    final t = await pickTransition(context, s['transition'] as Json, '이 장면으로 넘어올 때');
    if (t != null) await _editScene((s) => s['transition'] = t);
  }

  Future<void> sceneLook() async {
    if (_scene == null) return;
    await editLook(context, c, _scene);
  }

  // ---- several scenes (long-press and drag on the timeline) ----

  int get _rangeCount => c.range == null ? 0 : c.range!.$2 - c.range!.$1 + 1;

  Future<void> _editRange(void Function(Json scene) change, {bool history = true}) async {
    final r = c.range;
    if (r == null) return;
    final scenes = [for (var i = r.$1; i <= r.$2; i++) copyJson(c.project.scenes[i])];
    scenes.forEach(change);
    await _run('set_scenes', {'from': r.$1, 'scenes': scenes, 'history': history});
  }

  /// Re-packs only the selected scenes' photos into a layout; the rest stays as is.
  Future<void> rangeTemplate() async {
    final r = c.range;
    if (r == null) return;
    final t = await pickTemplate(context, '선택한 $_rangeCount개 장면 배치');
    if (t == null) return;
    final res = await _run('regroup_range', {'start': r.$1, 'end': r.$2, 'template': t});
    if (res is List && (res[1] as int) > (res[0] as int)) {
      c.selectRange(res[0] as int, (res[1] as int) - 1);
      if (context.mounted) toast(context, '선택한 구간만 ${templates[t]}(으)로 바꿨습니다. 길이는 그대로입니다');
    }
  }

  Future<void> rangeDuration() async {
    final r = c.range;
    if (r == null) return;
    final ms = c.project.scenes[r.$1]['duration_ms'] as int;
    await c.checkpoint();
    if (!context.mounted) return;
    await showSliderSheet(context, '장면마다 길이', ms / 1000, 0.3, 15, (v) => '${v.toStringAsFixed(1)}초', (v) async {
      await _editRange((s) => s['duration_ms'] = (v * 1000).round(), history: false);
    }, chips: [1, 1.5, 2, 3, 4, 5]);
  }

  Future<void> rangeMotion() async {
    final r = c.range;
    if (r == null) return;
    final current = ((c.project.scenes[r.$1]['cells'] as List).firstOrNull as Json?)?['motion'] as String?;
    final m = await pickChoice(context, '움직임 (선택한 $_rangeCount개 장면)', motions, current);
    if (m == null) return;
    await _editRange((s) {
      for (final cell in (s['cells'] as List).cast<Json>()) {
        cell['motion'] = m;
      }
    });
  }

  Future<void> rangeTransition() async {
    final r = c.range;
    if (r == null) return;
    final t = await pickTransition(context, c.project.scenes[r.$1]['transition'] as Json, '선택한 $_rangeCount개 장면 전환');
    if (t != null) await _editRange((s) => s['transition'] = t);
  }

  Future<void> rangeLook() async {
    final r = c.range;
    if (r != null) await editLook(context, c, r.$1, r.$2);
  }

  /// Still pictures and hard cuts for the selected scenes.
  Future<void> rangeClean() => _editRange((s) {
    s['transition'] = {'kind': 'None', 'duration_ms': 400};
    for (final cell in (s['cells'] as List).cast<Json>()) {
      cell['motion'] = 'None';
    }
  });

  Future<void> rangeDelete() async {
    final r = c.range;
    if (r == null) return;
    await _run('clear_scenes', {
      'indices': [for (var i = r.$1; i <= r.$2; i++) i],
    });
    c.deselect();
    if (context.mounted) toast(context, '사진을 빼고 빈 곳으로 남겼습니다. 뒤 시간은 그대로예요');
  }

  Future<void> rangePullOut() async {
    final r = c.range;
    if (r == null) return;
    await _run('remove_scenes', {
      'indices': [for (var i = r.$1; i <= r.$2; i++) i],
    });
    c.deselect();
  }

  // ---- music ----

  Future<void> musicVolume() async {
    final a = c.project.audio;
    if (a == null) return;
    await c.checkpoint();
    if (!context.mounted) return;
    await showSliderSheet(context, '볼륨', (a['volume'] as num).toDouble() * 100, 0, 100, (v) => '${v.round()}%', (v) async {
      final t = copyJson(c.project.audio!)..['volume'] = v / 100;
      await _run('set_audio_track', {'track': t, 'history': false});
      Native.playerVolume(v / 100);
    });
  }

  Future<void> musicFades() async {
    if (c.project.audio == null) return;
    await c.checkpoint();
    if (!context.mounted) return;
    await showModalBottomSheet<void>(
      context: context,
      builder: (_) => _FadeSheet(c: c),
    );
  }

  Future<void> musicStart() async {
    final a = c.project.audio;
    final m = c.project.audioMedia();
    if (a == null || m == null) return;
    final dur = ((m['duration_ms'] as int?) ?? 0) / 1000;
    await c.checkpoint();
    if (!context.mounted) return;
    final first = c.project.audioParts().firstOrNull;
    if (first == null) return;
    // After cuts, this moves the start of the first kept part.
    final cut = ((a['parts'] as List?) ?? const []).isNotEmpty;
    final max = cut ? (first.$2 - 100) / 1000 : (dur > 1 ? dur - 1 : 1.0);
    await showSliderSheet(context, '노래의 어디부터 쓸까요?', first.$1 / 1000, 0, max, (v) => formatTime((v * 1000).round()), (v) async {
      final t = copyJson(c.project.audio!);
      if (cut) {
        ((t['parts'] as List).first as Json)['start_ms'] = (v * 1000).round();
      } else {
        t['source_start_ms'] = (v * 1000).round();
      }
      await _run('set_audio_track', {'track': t, 'history': false});
    });
  }

  /// Splits the music at the playhead; the part after the cut gets selected.
  Future<void> musicSplit() async {
    final r = await _run('audio_split', {'t': c.playhead.value});
    if (r != true) {
      if (context.mounted) toast(context, '재생선을 음악 안쪽(자른 곳에서 조금 떨어진 곳)으로 옮긴 뒤 나누세요');
      return;
    }
    c.audioPart = c.project.audioSourceAt(c.playhead.value)?.$1 ?? 0;
    c.select(Sel.audio);
    if (context.mounted) toast(context, '음악을 나눴습니다. 필요 없는 부분을 눌러 [구간 삭제]하세요');
  }

  /// Removes the selected music part; the rest closes up, photos and lyrics stay put.
  Future<void> musicRemovePart() async {
    final r = await _run('audio_remove_part', {'index': c.audioPart});
    if (r == true) {
      c.audioPart = 0;
      if (context.mounted) toast(context, '그 부분을 잘라내고 나머지 음악을 이어 붙였습니다');
    }
  }

  Future<void> detectBeat() async {
    c.setBusy('박자 찾는 중');
    final r = await _run('detect_beat');
    c.setBusy(null);
    if (context.mounted) toast(context, r == null ? '박자를 찾지 못했습니다' : '박자 ${(r as num).round()} BPM');
  }

  Future<void> removeMusic() => _run('remove_audio');

  // ---- texts and stickers ----

  Future<void> _editOverlay(void Function(Json o) change, {bool history = true}) async {
    final o = c.selectedOverlay;
    if (o == null) return;
    final e = copyJson(o);
    change(e);
    await _run('set_overlay', {'overlay': e, 'history': history});
  }

  Future<void> editOverlayText() async {
    final o = c.selectedOverlay;
    if (o == null || o['text'] == null) return;
    final t = await askText(context, '글자 수정', o['text'] as String, true);
    if (t != null && t.trim().isNotEmpty) await _editOverlay((o) => o['text'] = t.trim());
  }

  Future<void> overlayColor() async {
    final color = await pickColor(context);
    if (color != null) await _editOverlay((o) => o['color'] = color);
  }

  Future<void> overlayAnim() async {
    final o = c.selectedOverlay;
    if (o == null) return;
    final a = await pickChoice(context, '등장 효과', textAnims, o['anim'] as String);
    if (a != null) await _editOverlay((o) => o['anim'] = a);
  }

  Future<void> overlayBounce() => _editOverlay((o) => o['bounce'] = !(o['bounce'] as bool));

  Future<void> overlayFlip() => _editOverlay((o) => o['flip'] = !(o['flip'] as bool));

  Future<void> overlayFromHere() => _editOverlay((o) {
    final len = (o['end_ms'] as int) - (o['start_ms'] as int);
    o['start_ms'] = c.playhead.value;
    o['end_ms'] = c.playhead.value + len;
  });

  Future<void> overlayToEnd() => _editOverlay((o) => o['end_ms'] = c.project.totalMs);

  Future<void> overlayToFront() async {
    final o = c.selectedOverlay;
    if (o != null) await _run('overlay_to_front', {'id': o['id']});
  }

  Future<void> deleteOverlay() async {
    final o = c.selectedOverlay;
    if (o != null) await _run('remove_overlay', {'id': o['id']});
  }

  // ---- lyrics ----

  Future<void> _editLyrics(void Function(List<Json> lyrics) change) async {
    final lyrics = [for (final l in c.project.lyrics) copyJson(l)];
    change(lyrics);
    await _run('set_lyrics', {'lyrics': lyrics});
  }

  Future<void> editLyric() async {
    final i = c.lyric;
    if (i == null) return;
    final t = await askText(context, '가사 수정', c.project.lyrics[i]['text'] as String, true);
    if (t != null) await _editLyrics((l) => l[i]['text'] = t);
  }

  Future<void> lyricStartHere() async {
    final i = c.lyric;
    if (i == null) return;
    await _editLyrics((l) {
      l[i]['start_ms'] = c.playhead.value;
      if ((l[i]['end_ms'] as int) <= c.playhead.value) l[i]['end_ms'] = c.playhead.value + 1000;
    });
  }

  Future<void> lyricEndHere() async {
    final i = c.lyric;
    if (i == null) return;
    final start = c.project.lyrics[i]['start_ms'] as int;
    if (c.playhead.value <= start) return;
    await _editLyrics((l) => l[i]['end_ms'] = c.playhead.value);
  }

  Future<void> deleteLyric() async {
    final i = c.lyric;
    if (i == null) return;
    await _editLyrics((l) => l.removeAt(i));
  }

  Future<void> subtitleStyle() async {
    await c.checkpoint();
    if (!context.mounted) return;
    await showModalBottomSheet<void>(
      context: context,
      isScrollControlled: true,
      builder: (_) => SubtitleSheet(c: c),
    );
  }

  List<ToolItem> items() {
    switch (c.sel) {
      case Sel.scene:
        return [
          ToolItem(Icons.content_cut, '분할', split),
          ToolItem(Icons.timer_outlined, '길이', duration),
          ToolItem(Icons.dashboard_outlined, '배치', sceneTemplate),
          ToolItem(Icons.image_outlined, '사진 교체', replacePhoto),
          ToolItem(Icons.open_with, '움직임', motion),
          ToolItem(Icons.crop, '채우기/맞춤', fitToggle),
          ToolItem(Icons.rotate_90_degrees_cw_outlined, '회전', rotate),
          ToolItem(Icons.center_focus_strong_outlined, '위치 초기화', resetFraming),
          ToolItem(Icons.auto_awesome_outlined, '필터', sceneLook),
          ToolItem(Icons.compare_arrows, '전환', sceneTransition),
          ToolItem(Icons.copy_outlined, '복제', duplicate),
          ToolItem(Icons.arrow_back, '앞으로', () => move(-1)),
          ToolItem(Icons.arrow_forward, '뒤로', () => move(1)),
          if (c.selectedScene != null && isEmptyScene(c.selectedScene!)) ToolItem(Icons.add_photo_alternate_outlined, '사진 넣기', () => fillGap(c.scene!)),
          ToolItem(Icons.delete_outline, c.selectedScene != null && isEmptyScene(c.selectedScene!) ? '빈 곳 없애기' : '삭제', deleteScene),
          if (c.selectedScene != null && !isEmptyScene(c.selectedScene!)) ToolItem(Icons.vertical_align_center, '당겨서 삭제', pullOut),
        ];
      case Sel.range:
        return [
          ToolItem(Icons.select_all, '전체 선택', () => c.selectRange(0, c.project.scenes.length - 1)),
          ToolItem(Icons.delete_outline, '삭제 ($_rangeCount)', rangeDelete),
          ToolItem(Icons.close, '선택 해제', c.deselect),
          ToolItem(Icons.dashboard_outlined, '배치', rangeTemplate),
          ToolItem(Icons.swap_horiz, '순서', () => openPhotoOrder(context, c, from: c.range?.$1, to: c.range?.$2)),
          ToolItem(Icons.timer_outlined, '길이', rangeDuration),
          ToolItem(Icons.open_with, '움직임', rangeMotion),
          ToolItem(Icons.compare_arrows, '전환', rangeTransition),
          ToolItem(Icons.auto_awesome_outlined, '필터', rangeLook),
          ToolItem(Icons.layers_clear_outlined, '효과 없애기', rangeClean),
          ToolItem(Icons.vertical_align_center, '당겨서 삭제', rangePullOut),
        ];
      case Sel.audio:
        return [
          ToolItem(Icons.content_cut, '분할', musicSplit),
          ToolItem(Icons.remove_circle_outline, '구간 삭제', musicRemovePart, enabled: c.project.audioParts().length > 1),
          ToolItem(Icons.volume_up_outlined, '볼륨', musicVolume),
          ToolItem(Icons.trending_down, '페이드', musicFades),
          ToolItem(Icons.start, '시작 지점', musicStart),
          ToolItem(Icons.graphic_eq, '박자 찾기', detectBeat),
          ToolItem(Icons.library_music_outlined, '교체', addMusic),
          ToolItem(Icons.music_off_outlined, '음악 빼기', removeMusic),
        ];
      case Sel.overlay:
        final isText = c.selectedOverlay?['text'] != null;
        return [
          if (isText) ToolItem(Icons.edit_outlined, '수정', editOverlayText),
          if (isText) ToolItem(Icons.palette_outlined, '색', overlayColor),
          if (isText) ToolItem(Icons.font_download_outlined, '글씨체', () => showFontSheet(context, c)),
          ToolItem(Icons.animation, '등장', overlayAnim),
          ToolItem(Icons.music_note_outlined, '박자 통통', overlayBounce),
          if (!isText) ToolItem(Icons.flip, '좌우 반전', overlayFlip),
          ToolItem(Icons.vertical_align_center, '여기부터', overlayFromHere),
          ToolItem(Icons.last_page, '끝까지', overlayToEnd),
          ToolItem(Icons.flip_to_front, '맨 앞으로', overlayToFront),
          ToolItem(Icons.delete_outline, '삭제', deleteOverlay),
        ];
      case Sel.lyric:
        return [
          ToolItem(Icons.edit_outlined, '수정', editLyric),
          ToolItem(Icons.first_page, '여기서 시작', lyricStartHere),
          ToolItem(Icons.last_page, '여기서 끝', lyricEndHere),
          ToolItem(Icons.text_fields, '자막 모양', subtitleStyle),
          ToolItem(Icons.list_alt, '가사 목록', openLyrics),
          ToolItem(Icons.delete_outline, '삭제', deleteLyric),
        ];
      case Sel.none:
        return [
          ToolItem(Icons.add_photo_alternate_outlined, '사진', addPhotos),
          ToolItem(Icons.music_note_outlined, '음악', addMusic),
          ToolItem(Icons.lyrics_outlined, '가사', openLyrics),
          ToolItem(Icons.auto_fix_high, '자동 맞춤', autoSync, enabled: c.project.scenes.isNotEmpty),
          ToolItem(Icons.dashboard_outlined, '배치', regroupAll, enabled: c.project.scenes.isNotEmpty),
          ToolItem(Icons.swap_horiz, '순서', () => openPhotoOrder(context, c), enabled: c.project.scenes.isNotEmpty),
          ToolItem(Icons.text_fields, '텍스트', addText),
          ToolItem(Icons.emoji_emotions_outlined, '스티커', addSticker),
          ToolItem(Icons.auto_awesome_outlined, '필터', lookAll),
          ToolItem(Icons.compare_arrows, '전환', transitionsAll, enabled: c.project.scenes.length > 1),
          ToolItem(Icons.aspect_ratio, '화면', frameSettings),
          ToolItem(Icons.subtitles_outlined, '자막 모양', subtitleStyle),
          ToolItem(Icons.font_download_outlined, '글씨체', () => showFontSheet(context, c)),
        ];
    }
  }
}

class ToolBar extends StatelessWidget {
  const ToolBar({super.key, required this.tools});
  final Tools tools;

  @override
  Widget build(BuildContext context) {
    final c = tools.c;
    final items = tools.items();
    return Container(
      color: panel,
      child: SafeArea(
        top: false,
        child: SizedBox(
          height: 72,
          child: Row(
            children: [
              if (c.sel != Sel.none)
                InkWell(
                  onTap: c.deselect,
                  child: const SizedBox(width: 48, child: Icon(Icons.keyboard_arrow_down, size: 28)),
                ),
              Expanded(
                child: ListView(
                  scrollDirection: Axis.horizontal,
                  padding: const EdgeInsets.symmetric(horizontal: 4),
                  children: [
                    for (final it in items)
                      InkWell(
                        onTap: it.enabled ? it.onTap : null,
                        borderRadius: BorderRadius.circular(8),
                        child: SizedBox(
                          width: 66,
                          child: Opacity(
                            opacity: it.enabled ? 1 : 0.35,
                            child: Column(
                              mainAxisAlignment: MainAxisAlignment.center,
                              children: [
                                Icon(it.icon, size: 24),
                                const SizedBox(height: 5),
                                Text(it.label, style: const TextStyle(fontSize: 11), maxLines: 1, overflow: TextOverflow.visible, softWrap: false),
                              ],
                            ),
                          ),
                        ),
                      ),
                  ],
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

// ---- shared sheets ----

class _SheetTitle extends StatelessWidget {
  const _SheetTitle(this.text);
  final String text;

  @override
  Widget build(BuildContext context) => Padding(
    padding: const EdgeInsets.fromLTRB(20, 0, 20, 8),
    child: Align(
      alignment: Alignment.centerLeft,
      child: Text(text, style: const TextStyle(fontSize: 17, fontWeight: FontWeight.w600)),
    ),
  );
}

Future<String?> pickChoice(BuildContext context, String title, Map<String, String> options, String? current) {
  return showModalBottomSheet<String>(
    context: context,
    builder: (context) => SafeArea(
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          _SheetTitle(title),
          Padding(
            padding: const EdgeInsets.fromLTRB(16, 0, 16, 16),
            child: Wrap(
              spacing: 8,
              runSpacing: 8,
              children: [for (final e in options.entries) ChoiceChip(label: Text(e.value), selected: e.key == current, onSelected: (_) => Navigator.pop(context, e.key))],
            ),
          ),
        ],
      ),
    ),
  );
}

Future<String?> pickTemplate(BuildContext context, String title) {
  return showModalBottomSheet<String>(
    context: context,
    builder: (context) => SafeArea(
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          _SheetTitle(title),
          Padding(
            padding: const EdgeInsets.fromLTRB(16, 0, 16, 16),
            child: Wrap(
              spacing: 14,
              runSpacing: 14,
              children: [
                for (final t in templates.keys)
                  InkWell(
                    onTap: () => Navigator.pop(context, t),
                    child: Column(
                      children: [
                        SizedBox(width: 54, height: 54, child: CustomPaint(painter: _TemplateIcon(t))),
                        const SizedBox(height: 4),
                        Text(templates[t]!, style: const TextStyle(fontSize: 11)),
                      ],
                    ),
                  ),
              ],
            ),
          ),
        ],
      ),
    ),
  );
}

class _TemplateIcon extends CustomPainter {
  _TemplateIcon(this.t);
  final String t;

  @override
  void paint(Canvas canvas, Size size) {
    final fill = Paint()..color = Colors.white24;
    final line = Paint()
      ..color = Colors.white70
      ..style = PaintingStyle.stroke
      ..strokeWidth = 1.5;
    for (final r in templateRects(t, t.startsWith('Big') ? 0.6 : 0.5)) {
      final rect = Rect.fromLTWH(r[0] * size.width + 1.5, r[1] * size.height + 1.5, r[2] * size.width - 3, r[3] * size.height - 3);
      canvas.drawRRect(RRect.fromRectAndRadius(rect, const Radius.circular(3)), fill);
      canvas.drawRRect(RRect.fromRectAndRadius(rect, const Radius.circular(3)), line);
    }
  }

  @override
  bool shouldRepaint(_TemplateIcon old) => old.t != t;
}

Future<Json?> pickTransition(BuildContext context, Json current, String title) {
  var kind = current['kind'] as String;
  var ms = ((current['duration_ms'] as int?) ?? 400).toDouble();
  return showModalBottomSheet<Json>(
    context: context,
    builder: (context) => StatefulBuilder(
      builder: (context, set) => SafeArea(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            _SheetTitle(title),
            Padding(
              padding: const EdgeInsets.symmetric(horizontal: 16),
              child: Wrap(
                spacing: 8,
                runSpacing: 8,
                children: [for (final e in transitions.entries) ChoiceChip(label: Text(e.value), selected: e.key == kind, onSelected: (_) => set(() => kind = e.key))],
              ),
            ),
            if (kind != 'None')
              Row(
                children: [
                  const SizedBox(width: 20),
                  const Text('길이'),
                  Expanded(
                    child: Slider(value: ms, min: 100, max: 2000, divisions: 19, label: '${(ms / 1000).toStringAsFixed(1)}초', onChanged: (v) => set(() => ms = v)),
                  ),
                  SizedBox(width: 44, child: Text('${(ms / 1000).toStringAsFixed(1)}초')),
                ],
              ),
            Padding(
              padding: const EdgeInsets.all(16),
              child: SizedBox(
                width: double.infinity,
                child: FilledButton(onPressed: () => Navigator.pop(context, {'kind': kind, 'duration_ms': ms.round()}), child: const Text('적용')),
              ),
            ),
          ],
        ),
      ),
    ),
  );
}

const _palette = <List<int>>[
  [255, 255, 255, 255],
  [0, 0, 0, 255],
  [255, 214, 79, 255],
  [255, 107, 107, 255],
  [255, 145, 200, 255],
  [124, 92, 255, 255],
  [77, 171, 247, 255],
  [81, 207, 102, 255],
];

Future<List<int>?> pickColor(BuildContext context) {
  return showModalBottomSheet<List<int>>(
    context: context,
    builder: (context) => SafeArea(
      child: Padding(
        padding: const EdgeInsets.fromLTRB(16, 0, 16, 20),
        child: Wrap(
          spacing: 14,
          runSpacing: 14,
          children: [
            for (final c in _palette)
              GestureDetector(
                onTap: () => Navigator.pop(context, c),
                child: CircleAvatar(
                  radius: 20,
                  backgroundColor: Colors.white24,
                  child: CircleAvatar(radius: 17, backgroundColor: Color.fromARGB(c[3], c[0], c[1], c[2])),
                ),
              ),
          ],
        ),
      ),
    ),
  );
}

/// A slider that applies while dragging. [apply] runs with history off; the
/// caller sets a checkpoint first so the whole drag is one undo step.
Future<void> showSliderSheet(
  BuildContext context,
  String title,
  double value,
  double min,
  double max,
  String Function(double) format,
  Future<void> Function(double) apply, {
  List<double> chips = const [],
}) {
  var v = value.clamp(min, max);
  var sending = false;
  double? pending;
  Future<void> send(double x) async {
    pending = x;
    if (sending) return;
    sending = true;
    while (pending != null) {
      final next = pending!;
      pending = null;
      await apply(next);
    }
    sending = false;
  }

  return showModalBottomSheet<void>(
    context: context,
    builder: (context) => StatefulBuilder(
      builder: (context, set) => SafeArea(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            _SheetTitle('$title · ${format(v)}'),
            Slider(
              value: v,
              min: min,
              max: max,
              onChanged: (x) {
                set(() => v = x);
                send(x);
              },
            ),
            if (chips.isNotEmpty)
              Wrap(
                spacing: 8,
                children: [
                  for (final x in chips)
                    ActionChip(
                      label: Text(format(x)),
                      onPressed: () {
                        set(() => v = x.clamp(min, max));
                        send(v);
                      },
                    ),
                ],
              ),
            const SizedBox(height: 16),
          ],
        ),
      ),
    ),
  );
}

/// Colour look of scenes [scene]..[last] (one scene without [last]) or of the whole project (null).
Future<void> editLook(BuildContext context, EditorController c, int? scene, [int? last]) async {
  await c.checkpoint();
  if (!context.mounted) return;
  await showModalBottomSheet<void>(
    context: context,
    isScrollControlled: true,
    builder: (_) => _LookSheet(c: c, scene: scene, last: last ?? scene),
  );
}

class _LookSheet extends StatefulWidget {
  const _LookSheet({required this.c, required this.scene, required this.last});
  final EditorController c;
  final int? scene;
  final int? last;

  @override
  State<_LookSheet> createState() => _LookSheetState();
}

class _LookSheetState extends State<_LookSheet> {
  late Json look;
  bool _sending = false;
  bool _again = false;

  EditorController get c => widget.c;

  @override
  void initState() {
    super.initState();
    final own = widget.scene == null ? null : c.project.scenes[widget.scene!]['look'] as Json?;
    look = copyJson(own ?? c.project.settings['look'] as Json);
  }

  Future<void> _send() async {
    if (_sending) {
      _again = true;
      return;
    }
    _sending = true;
    do {
      _again = false;
      if (widget.scene == null) {
        await c.tryRun('set_all_looks', {'look': look, 'history': false});
      } else {
        final scenes = [for (var i = widget.scene!; i <= widget.last!; i++) copyJson(c.project.scenes[i])..['look'] = copyJson(look)];
        await c.tryRun('set_scenes', {'from': widget.scene, 'scenes': scenes, 'history': false});
      }
    } while (_again);
    _sending = false;
  }

  void _set(String key, Object value) {
    setState(() => look[key] = value);
    _send();
  }

  Widget _slider(String label, String key, double min, double max) => Row(
    children: [
      SizedBox(width: 64, child: Text(label, style: const TextStyle(fontSize: 13))),
      Expanded(
        child: Slider(value: (look[key] as num).toDouble().clamp(min, max), min: min, max: max, onChanged: (v) => _set(key, v)),
      ),
    ],
  );

  @override
  Widget build(BuildContext context) {
    return SafeArea(
      child: Padding(
        padding: const EdgeInsets.fromLTRB(16, 0, 8, 12),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            _SheetTitle(
              widget.scene == null
                  ? '필터 · 모든 장면'
                  : widget.last == widget.scene
                  ? '필터 · 이 장면'
                  : '필터 · 선택한 ${widget.last! - widget.scene! + 1}개 장면',
            ),
            SizedBox(
              height: 40,
              child: ListView(
                scrollDirection: Axis.horizontal,
                children: [
                  for (final e in filters.entries)
                    Padding(
                      padding: const EdgeInsets.only(right: 8),
                      child: ChoiceChip(label: Text(e.value), selected: look['filter'] == e.key, onSelected: (_) => _set('filter', e.key)),
                    ),
                ],
              ),
            ),
            if (look['filter'] != 'None') _slider('강도', 'strength', 0, 1),
            _slider('밝기', 'brightness', -1, 1),
            _slider('대비', 'contrast', -1, 1),
            _slider('채도', 'saturation', -1, 1),
            _slider('색온도', 'warmth', -1, 1),
            Row(
              children: [
                TextButton(
                  onPressed: () {
                    setState(() => look = {...look, 'filter': 'None', 'strength': 1.0, 'brightness': 0.0, 'contrast': 0.0, 'saturation': 0.0, 'warmth': 0.0});
                    _send();
                  },
                  child: const Text('초기화'),
                ),
                const Spacer(),
                if (widget.scene != null)
                  TextButton(
                    onPressed: () async {
                      await c.tryRun('set_all_looks', {'look': look, 'history': false});
                      if (context.mounted) Navigator.pop(context);
                    },
                    child: const Text('모든 장면에 적용'),
                  ),
                FilledButton(onPressed: () => Navigator.pop(context), child: const Text('완료')),
              ],
            ),
          ],
        ),
      ),
    );
  }
}

class _FadeSheet extends StatefulWidget {
  const _FadeSheet({required this.c});
  final EditorController c;

  @override
  State<_FadeSheet> createState() => _FadeSheetState();
}

class _FadeSheetState extends State<_FadeSheet> {
  late Json track = copyJson(widget.c.project.audio!);

  void _set(String key, double secs) {
    setState(() => track[key] = (secs * 1000).round());
    widget.c.tryRun('set_audio_track', {'track': track, 'history': false});
  }

  @override
  Widget build(BuildContext context) {
    Widget row(String label, String key) {
      final v = (track[key] as int) / 1000;
      return Row(
        children: [
          const SizedBox(width: 20),
          SizedBox(width: 90, child: Text(label)),
          Expanded(
            child: Slider(value: v.clamp(0, 10), min: 0, max: 10, divisions: 20, onChanged: (x) => _set(key, x)),
          ),
          SizedBox(width: 48, child: Text('${v.toStringAsFixed(1)}초')),
        ],
      );
    }

    return SafeArea(
      child: Column(mainAxisSize: MainAxisSize.min, children: [const _SheetTitle('페이드'), row('점점 크게', 'fade_in_ms'), row('점점 작게', 'fade_out_ms'), const SizedBox(height: 12)]),
    );
  }
}

class _FrameSheet extends StatefulWidget {
  const _FrameSheet({required this.c});
  final EditorController c;

  @override
  State<_FrameSheet> createState() => _FrameSheetState();
}

class _FrameSheetState extends State<_FrameSheet> {
  EditorController get c => widget.c;
  late Json s = copyJson(c.project.settings);
  bool _checkpointed = false;

  Future<void> _apply({bool history = true}) async {
    if (!history && !_checkpointed) {
      _checkpointed = true;
      await c.checkpoint();
    }
    await c.tryRun('set_settings', {'settings': s, 'history': history});
  }

  @override
  Widget build(BuildContext context) {
    return SafeArea(
      child: Padding(
        padding: const EdgeInsets.fromLTRB(16, 0, 16, 16),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            const _SheetTitle('화면'),
            SwitchListTile(
              contentPadding: EdgeInsets.zero,
              title: const Text('자동 효과 (움직임·전환)'),
              subtitle: const Text('끄면 사진이 움직이지 않고 장면이 바로 바뀝니다. 모든 장면과 새로 넣는 사진에 적용', style: TextStyle(fontSize: 12)),
              value: (s['default_motion'] ?? 'Auto') != 'None',
              onChanged: (on) async {
                await c.tryRun('set_auto_effects', {'on': on});
                if (mounted) setState(() => s = copyJson(c.project.settings));
              },
            ),
            const Text('비율', style: TextStyle(color: Colors.white70)),
            const SizedBox(height: 6),
            Wrap(
              spacing: 8,
              children: [
                for (final a in aspects)
                  ChoiceChip(
                    label: Text(a.$1),
                    selected: s['width'] == a.$2 && s['height'] == a.$3,
                    onSelected: (_) {
                      setState(
                        () => s
                          ..['width'] = a.$2
                          ..['height'] = a.$3,
                      );
                      _apply();
                    },
                  ),
              ],
            ),
            const SizedBox(height: 14),
            const Text('칸 사이 간격', style: TextStyle(color: Colors.white70)),
            Slider(
              value: (s['cell_gap'] as num).toDouble().clamp(0, 0.05),
              max: 0.05,
              onChanged: (v) {
                setState(() => s['cell_gap'] = v);
                _apply(history: false);
              },
            ),
            const Text('모서리 둥글게', style: TextStyle(color: Colors.white70)),
            Slider(
              value: (s['cell_radius'] as num).toDouble().clamp(0, 0.3),
              max: 0.3,
              onChanged: (v) {
                setState(() => s['cell_radius'] = v);
                _apply(history: false);
              },
            ),
            const Text('움직임 세기', style: TextStyle(color: Colors.white70)),
            Slider(
              value: (s['motion_amount'] as num).toDouble().clamp(0, 0.3),
              max: 0.3,
              onChanged: (v) {
                setState(() => s['motion_amount'] = v);
                _apply(history: false);
              },
            ),
            const Text('배경색', style: TextStyle(color: Colors.white70)),
            const SizedBox(height: 6),
            Wrap(
              spacing: 10,
              children: [
                for (final col in _palette)
                  GestureDetector(
                    onTap: () {
                      setState(() => s['background'] = col);
                      _apply();
                    },
                    child: CircleAvatar(
                      radius: 16,
                      backgroundColor: Colors.white24,
                      child: CircleAvatar(radius: 13, backgroundColor: Color.fromARGB(255, col[0], col[1], col[2])),
                    ),
                  ),
              ],
            ),
          ],
        ),
      ),
    );
  }
}

class SubtitleSheet extends StatefulWidget {
  const SubtitleSheet({super.key, required this.c});
  final EditorController c;

  @override
  State<SubtitleSheet> createState() => _SubtitleSheetState();
}

class _SubtitleSheetState extends State<SubtitleSheet> {
  late Json st = copyJson(widget.c.project.subtitle);

  void _set(String key, Object? v) {
    setState(() => st[key] = v);
    widget.c.tryRun('set_subtitle', {'style': st, 'history': false});
  }

  @override
  Widget build(BuildContext context) {
    return SafeArea(
      child: Padding(
        padding: const EdgeInsets.fromLTRB(16, 0, 16, 16),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            const _SheetTitle('자막 모양'),
            ListTile(
              contentPadding: EdgeInsets.zero,
              leading: const Icon(Icons.open_with),
              title: const Text('미리보기에서 끌어 위치 옮기기'),
              trailing: const Icon(Icons.chevron_right),
              onTap: () {
                Navigator.pop(context);
                widget.c.editCaption(true);
              },
            ),
            ListTile(
              contentPadding: EdgeInsets.zero,
              leading: const Icon(Icons.font_download_outlined),
              title: const Text('글씨체'),
              trailing: const Icon(Icons.chevron_right),
              onTap: () async {
                await showFontSheet(context, widget.c);
                if (mounted) setState(() => st['font'] = widget.c.project.subtitle['font']);
              },
            ),
            SwitchListTile(contentPadding: EdgeInsets.zero, title: const Text('가사 자막 보이기'), value: st['enabled'] as bool, onChanged: (v) => _set('enabled', v)),
            SwitchListTile(contentPadding: EdgeInsets.zero, title: const Text('굵게'), value: st['bold'] as bool, onChanged: (v) => _set('bold', v)),
            SwitchListTile(
              contentPadding: EdgeInsets.zero,
              title: const Text('글자 뒤 상자'),
              value: st['box_color'] != null,
              onChanged: (v) => _set('box_color', v ? [0, 0, 0, 150] : null),
            ),
            const Text('크기', style: TextStyle(color: Colors.white70)),
            Slider(value: (st['size'] as num).toDouble().clamp(0.02, 0.12), min: 0.02, max: 0.12, onChanged: (v) => _set('size', v)),
            const Text('아래에서 높이', style: TextStyle(color: Colors.white70)),
            Slider(value: (st['bottom'] as num).toDouble().clamp(0.0, 0.8), max: 0.8, onChanged: (v) => _set('bottom', v)),
            const Text('글자색', style: TextStyle(color: Colors.white70)),
            const SizedBox(height: 6),
            Wrap(
              spacing: 10,
              children: [
                for (final col in _palette)
                  GestureDetector(
                    onTap: () => _set('color', col),
                    child: CircleAvatar(
                      radius: 16,
                      backgroundColor: Colors.white24,
                      child: CircleAvatar(radius: 13, backgroundColor: Color.fromARGB(255, col[0], col[1], col[2])),
                    ),
                  ),
              ],
            ),
            const SizedBox(height: 12),
            const Text('나타나는 방식', style: TextStyle(color: Colors.white70)),
            const SizedBox(height: 6),
            Wrap(
              spacing: 8,
              children: [for (final e in textAnims.entries) ChoiceChip(label: Text(e.value), selected: st['anim'] == e.key, onSelected: (_) => _set('anim', e.key))],
            ),
          ],
        ),
      ),
    );
  }
}
