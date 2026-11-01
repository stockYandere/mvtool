// The video preview: frames from the engine, tap to select a picture cell or
// overlay, drag/pinch/rotate to move and size them.

import 'dart:async';
import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/material.dart';

import '../model.dart';
import 'controller.dart';

/// Sends the latest of a stream of edits, one at a time (drags make many).
class Throttle {
  Throttle(this.c);
  final EditorController c;
  bool _busy = false;
  (String, Map<String, Object?>)? _pending;

  void send(String op, Map<String, Object?> args) {
    _pending = (op, {...args, 'history': false});
    if (!_busy) _pump();
  }

  Future<void> _pump() async {
    while (_pending != null) {
      final (op, args) = _pending!;
      _pending = null;
      _busy = true;
      try {
        await c.run(op, args);
      } catch (_) {
        // A dropped intermediate step is fine; the next one carries the latest state.
      }
      _busy = false;
    }
  }
}

class Preview extends StatefulWidget {
  const Preview({super.key, required this.c, required this.onFillCell, required this.onAddPhotos, required this.onAddMusic});
  final EditorController c;

  /// Tapped "+" on an empty cell: (scene, cell).
  final void Function(int scene, int cell) onFillCell;

  /// The start buttons of an empty project.
  final VoidCallback onAddPhotos;
  final VoidCallback onAddMusic;

  @override
  State<Preview> createState() => _PreviewState();
}

enum _Drag { none, overlay, cell, caption }

class _PreviewState extends State<Preview> {
  ui.Image? _image;
  bool _rendering = false;
  bool _dirty = true;
  Size _size = Size.zero;
  double _dpr = 1;
  List<double>? _overlayRect;
  late final Throttle _throttle = Throttle(widget.c);

  _Drag _drag = _Drag.none;
  Json? _start;
  Json? _editing;
  double _startRotation = 0;

  EditorController get c => widget.c;

  @override
  void initState() {
    super.initState();
    c.addListener(_changed);
    c.playhead.addListener(_request);
  }

  @override
  void dispose() {
    c.removeListener(_changed);
    c.playhead.removeListener(_request);
    _image?.dispose();
    super.dispose();
  }

  void _changed() {
    _request();
    _fetchOverlayRect();
    _fetchCaptionRect();
  }

  /// Box of the subtitle line while it is being moved.
  List<double>? _captionRect;

  Future<void> _fetchCaptionRect() async {
    if (!c.captionEdit) {
      if (_captionRect != null) setState(() => _captionRect = null);
      return;
    }
    try {
      final r = (await c.engine.call('subtitle_rect', {'t': c.playhead.value}))['result'] as List;
      if (mounted) setState(() => _captionRect = r.map((v) => (v as num).toDouble()).toList());
    } catch (_) {}
  }

  Future<void> _fetchOverlayRect() async {
    final o = c.selectedOverlay;
    if (o == null) {
      if (_overlayRect != null) setState(() => _overlayRect = null);
      return;
    }
    try {
      final r = (await c.engine.call('overlay_rect', {'id': o['id']}))['result'] as List?;
      if (mounted) setState(() => _overlayRect = r?.map((v) => (v as num).toDouble()).toList());
    } catch (_) {}
  }

  void _request() {
    _dirty = true;
    if (!_rendering) _render();
  }

  Future<void> _render() async {
    if (_size.isEmpty) return;
    _rendering = true;
    while (_dirty) {
      _dirty = false;
      // Fewer pixels than the screen: the engine renders on the CPU.
      final longSide = math.max(_size.width, _size.height) * _dpr;
      final k = math.min(1.0, (c.playing ? 720 : 1080) / longSide) * _dpr;
      final w = math.max(2, (_size.width * k).round());
      final h = math.max(2, (_size.height * k).round());
      final img = await c.engine.frame(c.playhead.value, w, h);
      if (!mounted) {
        img?.dispose();
        return;
      }
      if (img != null) {
        setState(() {
          _image?.dispose();
          _image = img;
        });
      }
    }
    _rendering = false;
  }

  Offset _norm(Offset p) => Offset(p.dx / _size.width, p.dy / _size.height);

  Future<void> _tap(Offset pos) async {
    if (c.captionEdit) return;
    final n = _norm(pos);
    final r = (await c.engine.call('hit', {'t': c.playhead.value, 'x': n.dx, 'y': n.dy}))['result'] as Json;
    if (r['overlay'] != null) {
      c.select(Sel.overlay, overlay: r['overlay'] as int);
    } else if (r['scene'] != null) {
      final same = c.sel == Sel.scene && c.scene == r['scene'] && c.cell == r['cell'];
      if (same) {
        c.deselect();
      } else {
        c.select(Sel.scene, scene: r['scene'] as int, cell: r['cell'] as int?);
      }
    } else {
      c.deselect();
    }
  }

  List<double>? _cellRect() {
    final s = c.selectedScene;
    if (s == null || c.cell == null) return null;
    if (c.project.sceneAt(c.playhead.value) != c.scene) return null;
    final rects = templateRects(s['template'] as String, (s['ratio'] as num?)?.toDouble() ?? 0.5);
    return c.cell! < rects.length ? rects[c.cell!] : null;
  }

  bool _overlayVisible() {
    final o = c.selectedOverlay;
    final t = c.playhead.value;
    return o != null && t >= (o['start_ms'] as int) && t < (o['end_ms'] as int);
  }

  bool _inside(List<double>? r, Offset n) => r != null && n.dx >= r[0] && n.dx <= r[0] + r[2] && n.dy >= r[1] && n.dy <= r[1] + r[3];

  void _scaleStart(ScaleStartDetails d) {
    final n = _norm(d.localFocalPoint);
    final o = c.selectedOverlay;
    if (c.captionEdit) {
      // Anywhere on the preview moves the subtitles.
      _drag = _Drag.caption;
      _start = copyJson(c.project.subtitle);
    } else if (o != null && _overlayVisible() && _inside(_overlayRect, n)) {
      _drag = _Drag.overlay;
      _start = copyJson(o);
      _startRotation = (o['rotation'] as num).toDouble();
    } else if (_inside(_cellRect(), n)) {
      _drag = _Drag.cell;
      _start = copyJson(c.selectedScene!);
    } else {
      _drag = _Drag.none;
      return;
    }
    _editing = copyJson(_start!);
    c.checkpoint();
  }

  void _scaleUpdate(ScaleUpdateDetails d) {
    final start = _start;
    final e = _editing;
    if (start == null || e == null) return;
    final dx = d.focalPointDelta.dx / _size.width;
    final dy = d.focalPointDelta.dy / _size.height;
    if (_drag == _Drag.caption) {
      // Keep the whole line inside the frame.
      final half = math.min(0.5, (_captionRect?[2] ?? 0.1) / 2);
      e['center_x'] = (((e['center_x'] as num?) ?? 0.5) + dx).clamp(half, 1 - half);
      e['bottom'] = ((e['bottom'] as num) - dy).clamp(0.0, 0.9);
      final r = _captionRect;
      if (r != null) setState(() => _captionRect = [(e['center_x'] as double) - r[2] / 2, r[1] + dy, r[2], r[3]]);
      _throttle.send('set_subtitle', {'style': e});
      return;
    }
    if (_drag == _Drag.overlay) {
      e['x'] = ((e['x'] as num) + dx).clamp(-0.2, 1.2);
      e['y'] = ((e['y'] as num) + dy).clamp(-0.2, 1.4);
      e['size'] = ((start['size'] as num) * d.scale).clamp(0.02, 2.0);
      e['rotation'] = _startRotation + d.rotation * 180 / math.pi;
      _overlayRect = null;
      _throttle.send('set_overlay', {'overlay': e});
    } else if (_drag == _Drag.cell) {
      final cell = (e['cells'] as List)[c.cell!] as Json;
      final r = _cellRect() ?? [0, 0, 1, 1];
      final startCell = (start['cells'] as List)[c.cell!] as Json;
      final zoom = ((startCell['zoom'] as num) * d.scale).clamp(1.0, 5.0);
      cell['zoom'] = zoom;
      // Dragging right shows more of the left side.
      cell['pan_x'] = ((cell['pan_x'] as num) - dx / r[2] * 2 / zoom).clamp(-1.0, 1.0);
      cell['pan_y'] = ((cell['pan_y'] as num) - dy / r[3] * 2 / zoom).clamp(-1.0, 1.0);
      _throttle.send('set_scene', {'index': c.scene, 'scene': e});
    }
  }

  void _scaleEnd(ScaleEndDetails d) {
    _drag = _Drag.none;
    _start = null;
    _editing = null;
    Timer(const Duration(milliseconds: 150), _fetchOverlayRect);
  }

  @override
  Widget build(BuildContext context) {
    final p = c.project;
    return Center(
      child: AspectRatio(
        aspectRatio: p.width / p.height,
        child: LayoutBuilder(
          builder: (context, box) {
            final size = box.biggest;
            final dpr = MediaQuery.devicePixelRatioOf(context);
            if (size != _size || dpr != _dpr) {
              _size = size;
              _dpr = dpr;
              WidgetsBinding.instance.addPostFrameCallback((_) => _request());
            }
            final cellRect = _cellRect();
            return GestureDetector(
              key: c.previewKey,
              onTapUp: (d) => _tap(d.localPosition),
              onScaleStart: _scaleStart,
              onScaleUpdate: _scaleUpdate,
              onScaleEnd: _scaleEnd,
              child: Stack(
                fit: StackFit.expand,
                children: [
                  const ColoredBox(color: Colors.black),
                  if (_image != null) RawImage(image: _image, fit: BoxFit.fill, filterQuality: FilterQuality.medium),
                  if (p.scenes.isEmpty) _startPanel(),
                  // A tray photo over an empty project: it becomes the first scene.
                  ValueListenableBuilder<int?>(
                    valueListenable: c.timelineDrop,
                    builder: (context, cut, _) => cut == null || p.scenes.isNotEmpty
                        ? const SizedBox.shrink()
                        : IgnorePointer(
                            child: DecoratedBox(
                              decoration: BoxDecoration(
                                color: const Color(0x407C5CFF),
                                border: Border.all(color: const Color(0xFF7C5CFF), width: 4),
                              ),
                            ),
                          ),
                  ),
                  if (!c.playing && !c.captionEdit) ..._emptyCells(size),
                  if (c.captionEdit) ..._captionBox(size),
                  // Where a tray photo being dragged would land.
                  ValueListenableBuilder<(int, int)?>(
                    valueListenable: c.dropTarget,
                    builder: (context, target, _) {
                      if (target == null || target.$1 >= p.scenes.length) return const SizedBox.shrink();
                      final scene = p.scenes[target.$1];
                      final rects = templateRects(scene['template'] as String, (scene['ratio'] as num?)?.toDouble() ?? 0.5);
                      if (target.$2 >= rects.length) return const SizedBox.shrink();
                      final r = rects[target.$2];
                      return Positioned(
                        left: r[0] * size.width,
                        top: r[1] * size.height,
                        width: r[2] * size.width,
                        height: r[3] * size.height,
                        child: IgnorePointer(
                          child: DecoratedBox(
                            decoration: BoxDecoration(
                              color: const Color(0x407C5CFF),
                              border: Border.all(color: const Color(0xFF7C5CFF), width: 4),
                            ),
                          ),
                        ),
                      );
                    },
                  ),
                  if (cellRect != null && !c.playing) _box(cellRect, size, Colors.white),
                  if (_overlayRect != null && !c.playing && _overlayVisible()) _box(_overlayRect!, size, const Color(0xFFFFD54F)),
                ],
              ),
            );
          },
        ),
      ),
    );
  }

  /// The subtitle box being moved, and a [완료] button.
  List<Widget> _captionBox(Size size) {
    final r = _captionRect;
    final hasLine = c.project.lyrics.any((l) => (l['start_ms'] as int) <= c.playhead.value && c.playhead.value < (l['end_ms'] as int));
    return [
      const ColoredBox(color: Color(0x33000000)),
      if (r != null)
        Positioned(
          left: r[0] * size.width,
          top: r[1] * size.height,
          width: r[2] * size.width,
          height: r[3] * size.height,
          child: IgnorePointer(
            child: DecoratedBox(
              decoration: BoxDecoration(border: Border.all(color: const Color(0xFFFFD54F), width: 2)),
              child: hasLine
                  ? null
                  : const Center(
                      child: Text('자막 위치', style: TextStyle(color: Colors.white70)),
                    ),
            ),
          ),
        ),
      Positioned(
        top: 8,
        left: 0,
        right: 0,
        child: Center(
          child: Material(
            color: Colors.black87,
            borderRadius: BorderRadius.circular(20),
            child: const Padding(
              padding: EdgeInsets.symmetric(horizontal: 12, vertical: 6),
              child: Text('끌어서 자막 위치를 옮기세요', style: TextStyle(fontSize: 12)),
            ),
          ),
        ),
      ),
      Positioned(
        top: 44,
        left: 0,
        right: 0,
        child: Center(
          child: FilledButton(onPressed: () => c.editCaption(false), child: const Text('위치 완료')),
        ),
      ),
    ];
  }

  /// An empty project: start with photos or with the music, in either order.
  Widget _startPanel() {
    final music = c.project.audioMedia()?['name'] as String?;
    return Center(
      child: Padding(
        padding: const EdgeInsets.all(16),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            const Text('무엇부터 넣을까요?', style: TextStyle(color: Colors.white70)),
            const SizedBox(height: 14),
            FilledButton.icon(onPressed: widget.onAddPhotos, icon: const Icon(Icons.add_photo_alternate_outlined), label: const Text('사진 넣기')),
            const SizedBox(height: 10),
            music == null
                ? OutlinedButton.icon(onPressed: widget.onAddMusic, icon: const Icon(Icons.music_note_outlined), label: const Text('음악 넣기'))
                : Text(
                    '♪ $music',
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: const TextStyle(color: Colors.white54, fontSize: 12),
                  ),
          ],
        ),
      ),
    );
  }

  /// A "+" on every empty cell of the scene under the playhead, to fill it with a tap.
  List<Widget> _emptyCells(Size size) {
    final p = c.project;
    final i = p.sceneAt(c.playhead.value);
    if (i == null) return const [];
    final scene = p.scenes[i];
    final cells = (scene['cells'] as List).cast<Json>();
    final rects = templateRects(scene['template'] as String, (scene['ratio'] as num?)?.toDouble() ?? 0.5);
    return [
      for (var k = 0; k < rects.length; k++)
        if (k >= cells.length || cells[k]['media'] == null)
          Positioned(
            left: rects[k][0] * size.width,
            top: rects[k][1] * size.height,
            width: rects[k][2] * size.width,
            height: rects[k][3] * size.height,
            child: Padding(
              padding: const EdgeInsets.all(6),
              child: Material(
                color: Colors.white10,
                shape: RoundedRectangleBorder(
                  borderRadius: BorderRadius.circular(8),
                  side: const BorderSide(color: Colors.white38, width: 1.5),
                ),
                child: InkWell(
                  borderRadius: BorderRadius.circular(8),
                  onTap: () => widget.onFillCell(i, k),
                  child: const Center(
                    child: Column(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        Icon(Icons.add_photo_alternate_outlined, size: 30, color: Colors.white70),
                        SizedBox(height: 4),
                        Text('사진 넣기', style: TextStyle(fontSize: 12, color: Colors.white70)),
                      ],
                    ),
                  ),
                ),
              ),
            ),
          ),
    ];
  }

  Widget _box(List<double> r, Size size, Color color) => Positioned(
    left: r[0] * size.width,
    top: r[1] * size.height,
    width: r[2] * size.width,
    height: r[3] * size.height,
    child: IgnorePointer(
      child: DecoratedBox(
        decoration: BoxDecoration(border: Border.all(color: color, width: 2)),
      ),
    ),
  );
}
