// CapCut-style timeline: the playhead stays in the middle and the tracks slide
// under it. Drag to scrub, pinch to zoom, tap to select, drag handles to trim.

import 'dart:async';
import 'dart:io';
import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../model.dart';
import '../theme.dart';
import 'controller.dart';
import 'preview.dart' show Throttle;

/// Small decoded thumbnails of picture files, shared by every painter.
class Thumbs extends ChangeNotifier {
  Thumbs._();
  static final instance = Thumbs._();
  final _images = <String, ui.Image?>{};

  ui.Image? get(String path) {
    if (_images.containsKey(path)) return _images[path];
    _images[path] = null;
    _load(path);
    return null;
  }

  Future<void> _load(String path) async {
    try {
      final bytes = await File(path).readAsBytes();
      final codec = await ui.instantiateImageCodec(bytes, targetHeight: 120);
      _images[path] = (await codec.getNextFrame()).image;
      notifyListeners();
    } catch (_) {}
  }
}

const _ruler = 22.0;
const _sceneH = 58.0;
const _audioH = 40.0;
const _laneH = 26.0;
const _gap = 6.0;
const _handle = 16.0;

enum _Mode { none, scrub, sceneEnd, sceneStart, overlayStart, overlayEnd, overlayMove, lyricStart, lyricEnd, audioMove, audioTrimStart, audioTrimEnd }

class Timeline extends StatefulWidget {
  const Timeline({super.key, required this.c, required this.onAddPhotos, required this.onFillGap});
  final EditorController c;
  final VoidCallback onAddPhotos;

  /// Tapped an empty slot: fill it with photos.
  final void Function(int scene) onFillGap;

  @override
  State<Timeline> createState() => _TimelineState();
}

class _TimelineState extends State<Timeline> {
  double _pxPerMs = 0.05;
  double _zoomStart = 0.05;
  _Mode _mode = _Mode.none;
  int _grabMs = 0;
  Json? _editing;
  int _editIndex = 0;
  late final Throttle _throttle = Throttle(widget.c);
  double _width = 0;

  // Long-press-and-drag range selection of scenes.
  int? _rangeAnchor;
  double _rangeX = 0;
  Timer? _edgeScroll;

  int? _sceneUnder(double x) {
    final t = _ms(x).clamp(0, math.max(0, c.project.totalMs - 1)).toInt();
    return c.project.sceneAt(t);
  }

  void _rangeStart(LongPressStartDetails d) {
    final y = d.localPosition.dy;
    if (y < _scenesTop || y >= _scenesTop + _sceneH) return;
    final t = _ms(d.localPosition.dx);
    if (t < 0 || t > c.project.totalMs) return;
    final i = _sceneUnder(d.localPosition.dx);
    if (i == null) return;
    if (c.playing) c.pause();
    HapticFeedback.selectionClick();
    _rangeAnchor = i;
    _rangeX = d.localPosition.dx;
    c.selectRange(i, i);
    // Near the edges the track keeps sliding so the selection can grow past the screen.
    _edgeScroll = Timer.periodic(const Duration(milliseconds: 30), (_) {
      const edge = 48.0;
      final dx = _rangeX < edge ? _rangeX - edge : (_rangeX > _width - edge ? _rangeX - (_width - edge) : 0.0);
      if (dx == 0) return;
      c.seek(c.playhead.value + (dx * 0.25 / _pxPerMs).round());
      _rangeExtend();
    });
  }

  void _rangeMove(LongPressMoveUpdateDetails d) {
    _rangeX = d.localPosition.dx;
    _rangeExtend();
  }

  void _rangeExtend() {
    final anchor = _rangeAnchor;
    final i = _sceneUnder(_rangeX);
    if (anchor == null || i == null) return;
    if (c.range != (math.min(anchor, i), math.max(anchor, i))) c.selectRange(anchor, i);
  }

  void _rangeDone() {
    _edgeScroll?.cancel();
    _edgeScroll = null;
    _rangeAnchor = null;
  }

  @override
  void initState() {
    super.initState();
    c.timelineCutAt = _cutAt;
    c.fitTimeline = _fit;
  }

  @override
  void dispose() {
    _edgeScroll?.cancel();
    if (c.timelineCutAt == _cutAt) c.timelineCutAt = null;
    if (c.fitTimeline == _fit) c.fitTimeline = null;
    super.dispose();
  }

  /// Zooms so the whole video fits the width, playhead at the start.
  void _fit() {
    final total = c.total;
    if (total <= 0 || _width <= 0) return;
    setState(() => _pxPerMs = ((_width / 2 - 24) / total).clamp(0.004, 0.6));
    c.seek(0);
  }

  /// The cut nearest a screen position over the timeline (where a dropped photo goes).
  int? _cutAt(Offset global) {
    final box = context.findRenderObject() as RenderBox?;
    if (box == null || !box.hasSize) return null;
    final local = box.globalToLocal(global);
    if (!(Offset.zero & box.size).contains(local)) return null;
    final p = c.project;
    if (p.scenes.isEmpty) return 0;
    final t = _ms(local.dx);
    if (t <= 0) return 0;
    if (t >= p.totalMs) return p.scenes.length;
    final i = p.sceneAt(t)!;
    final mid = p.sceneStart(i) + (p.scenes[i]['duration_ms'] as int) / 2;
    return t < mid ? i : i + 1;
  }

  EditorController get c => widget.c;

  /// Rows: (top, height) of each track.
  double get _scenesTop => _ruler;
  double get _audioTop => _scenesTop + _sceneH + _gap;
  double get _lyricsTop => _audioTop + _audioH + _gap;
  double get _overlaysTop => _lyricsTop + _laneH + _gap;

  double _x(int ms) => _width / 2 + (ms - c.playhead.value) * _pxPerMs;
  int _ms(double x) => (c.playhead.value + (x - _width / 2) / _pxPerMs).round();

  List<int> _overlayLanes() {
    final ends = <int>[];
    final lanes = <int>[];
    for (final o in c.project.overlays) {
      final s = o['start_ms'] as int;
      var lane = ends.indexWhere((e) => e <= s);
      if (lane < 0) {
        lane = ends.length;
        ends.add(0);
      }
      ends[lane] = o['end_ms'] as int;
      lanes.add(lane);
    }
    return lanes;
  }

  void _tap(Offset p) {
    final t = _ms(p.dx);
    final y = p.dy;
    final project = c.project;
    if (y >= _scenesTop && y < _scenesTop + _sceneH) {
      final i = project.sceneAt(t);
      if (i != null && t >= 0 && t <= project.totalMs) {
        if (isEmptyScene(project.scenes[i])) {
          widget.onFillGap(i);
        } else {
          c.sel == Sel.scene && c.scene == i ? c.deselect() : c.select(Sel.scene, scene: i);
        }
        return;
      }
    } else if (y >= _audioTop && y < _audioTop + _audioH) {
      final r = project.audioRange();
      if (r != null && t >= r.$1 && t <= r.$2) {
        // A tap picks the music part under the finger (for cutting).
        final part = project.audioSourceAt(math.min(t, r.$2 - 1))?.$1 ?? 0;
        if (c.sel == Sel.audio && c.audioPart == part) {
          c.deselect();
        } else {
          c.audioPart = part;
          c.select(Sel.audio);
        }
        return;
      }
    } else if (y >= _lyricsTop && y < _lyricsTop + _laneH) {
      final i = project.lyrics.indexWhere((l) => t >= (l['start_ms'] as int) && t < (l['end_ms'] as int));
      if (i >= 0) {
        c.select(Sel.lyric, lyric: i);
        return;
      }
    } else if (y >= _overlaysTop) {
      final lane = ((y - _overlaysTop) / _laneH).floor();
      final lanes = _overlayLanes();
      for (var i = project.overlays.length - 1; i >= 0; i--) {
        final o = project.overlays[i];
        if (lanes[i] == lane && t >= (o['start_ms'] as int) && t < (o['end_ms'] as int)) {
          c.select(Sel.overlay, overlay: o['id'] as int);
          return;
        }
      }
    }
    c.deselect();
  }

  bool _near(double x, int ms) => (x - _x(ms)).abs() < _handle * 1.4;

  void _start(ScaleStartDetails d) {
    final p = d.localFocalPoint;
    final y = p.dy;
    _zoomStart = _pxPerMs;
    _mode = _Mode.scrub;
    if (d.pointerCount > 1) return;
    final project = c.project;
    if (c.sel == Sel.scene && c.scene != null && y >= _scenesTop && y < _scenesTop + _sceneH) {
      // Each handle moves one cut: the scene beside it gives or takes the time.
      final start = project.sceneStart(c.scene!);
      final end = project.sceneStart(c.scene! + 1);
      if (_near(p.dx, end)) {
        _mode = _Mode.sceneEnd;
        _editIndex = c.scene! + 1;
      } else if (c.scene! > 0 && _near(p.dx, start)) {
        _mode = _Mode.sceneStart;
        _editIndex = c.scene!;
      }
    } else if (c.sel == Sel.overlay && y >= _overlaysTop) {
      final o = c.selectedOverlay;
      final lane = o == null ? -1 : _overlayLanes()[project.overlays.indexOf(o)];
      final top = _overlaysTop + lane * _laneH;
      if (o != null && y >= top && y < top + _laneH) {
        final (s, e) = (o['start_ms'] as int, o['end_ms'] as int);
        _editing = copyJson(o);
        if (_near(p.dx, e)) {
          _mode = _Mode.overlayEnd;
        } else if (_near(p.dx, s)) {
          _mode = _Mode.overlayStart;
        } else if (_ms(p.dx) > s && _ms(p.dx) < e) {
          _mode = _Mode.overlayMove;
          _grabMs = _ms(p.dx) - s;
        }
      }
    } else if (c.sel == Sel.lyric && c.lyric != null && y >= _lyricsTop && y < _lyricsTop + _laneH) {
      final l = project.lyrics[c.lyric!];
      if (_near(p.dx, l['end_ms'] as int)) {
        _mode = _Mode.lyricEnd;
      } else if (_near(p.dx, l['start_ms'] as int)) {
        _mode = _Mode.lyricStart;
      }
      _editIndex = c.lyric!;
    } else if (c.sel == Sel.audio && y >= _audioTop && y < _audioTop + _audioH) {
      final r = project.audioRange();
      if (r != null && _near(p.dx, r.$1)) {
        _mode = _Mode.audioTrimStart;
      } else if (r != null && _near(p.dx, r.$2)) {
        _mode = _Mode.audioTrimEnd;
      } else if (r != null && _ms(p.dx) >= r.$1 && _ms(p.dx) <= r.$2) {
        _mode = _Mode.audioMove;
        _editing = copyJson(project.audio!);
        _grabMs = _ms(p.dx) - r.$1;
      }
    }
    if (_mode != _Mode.scrub) {
      c.checkpoint();
    } else if (c.playing) {
      c.pause();
    }
  }

  /// Snaps a time to the playhead and scene cuts when close (8 px).
  int _snap(int ms) {
    final targets = [
      c.playhead.value,
      for (var i = 0; i <= c.project.scenes.length; i++) c.project.sceneStart(i),
      for (final l in c.project.lyrics) ...[l['start_ms'] as int, l['end_ms'] as int],
    ];
    for (final t in targets) {
      if ((t - ms).abs() * _pxPerMs < 8) return t;
    }
    return ms;
  }

  void _update(ScaleUpdateDetails d) {
    if (d.pointerCount > 1 && d.scale != 1.0) {
      setState(() => _pxPerMs = (_zoomStart * d.scale).clamp(0.004, 0.6));
      return;
    }
    final x = d.localFocalPoint.dx;
    final e = _editing;
    switch (_mode) {
      case _Mode.scrub:
        c.seek((c.playhead.value - d.focalPointDelta.dx / _pxPerMs).round());
      case _Mode.sceneEnd || _Mode.sceneStart:
        _throttle.send('move_cut', {'cut': _editIndex, 't': math.max(0, _snap(_ms(x)))});
      case _Mode.overlayEnd:
        e!['end_ms'] = math.max((e['start_ms'] as int) + 100, _snap(_ms(x)));
        _throttle.send('set_overlay', {'overlay': e});
      case _Mode.overlayStart:
        e!['start_ms'] = _snap(_ms(x)).clamp(0, (e['end_ms'] as int) - 100);
        _throttle.send('set_overlay', {'overlay': e});
      case _Mode.overlayMove:
        final len = (e!['end_ms'] as int) - (e['start_ms'] as int);
        final s = math.max(0, _snap(_ms(x) - _grabMs));
        e['start_ms'] = s;
        e['end_ms'] = s + len;
        _throttle.send('set_overlay', {'overlay': e});
      case _Mode.lyricStart || _Mode.lyricEnd:
        final lyrics = [for (final l in c.project.lyrics) copyJson(l)];
        final l = lyrics[_editIndex];
        if (_mode == _Mode.lyricEnd) {
          l['end_ms'] = math.max((l['start_ms'] as int) + 100, _snap(_ms(x)));
        } else {
          l['start_ms'] = _snap(_ms(x)).clamp(0, (l['end_ms'] as int) - 100);
        }
        _throttle.send('set_lyrics', {'lyrics': lyrics});
      case _Mode.audioMove:
        e!['timeline_start_ms'] = math.max(0, _snap(_ms(x) - _grabMs));
        _throttle.send('set_audio_track', {'track': e});
      case _Mode.audioTrimStart || _Mode.audioTrimEnd:
        _throttle.send('audio_trim', {'start': _mode == _Mode.audioTrimStart, 't': math.max(0, _snap(_ms(x)))});
      case _Mode.none:
        break;
    }
  }

  @override
  Widget build(BuildContext context) {
    return LayoutBuilder(
      builder: (context, box) {
        _width = box.maxWidth;
        final lanes = _overlayLanes();
        final laneCount = lanes.isEmpty ? 1 : lanes.reduce(math.max) + 1;
        final height = _overlaysTop + laneCount * _laneH + 8;
        return GestureDetector(
          behavior: HitTestBehavior.opaque,
          onTapUp: (d) => _tap(d.localPosition),
          onLongPressStart: _rangeStart,
          onLongPressMoveUpdate: _rangeMove,
          onLongPressEnd: (_) => _rangeDone(),
          onLongPressCancel: _rangeDone,
          onScaleStart: _start,
          onScaleUpdate: _update,
          onScaleEnd: (_) => _mode = _Mode.none,
          child: SingleChildScrollView(
            physics: const NeverScrollableScrollPhysics(),
            child: SizedBox(
              height: math.max(height, box.maxHeight.isFinite ? box.maxHeight : height),
              child: Stack(
                children: [
                  Positioned.fill(child: CustomPaint(painter: _TimelinePainter(this, lanes, Listenable.merge([c, c.playhead, c.timelineDrop, Thumbs.instance])))),
                  // Add photos at the end of the track, like CapCut's "+".
                  ValueListenableBuilder<int>(
                    valueListenable: c.playhead,
                    builder: (context, t, _) {
                      final x = _x(c.project.totalMs) + 8;
                      return Positioned(
                        left: x.clamp(_width / 2 + 8, _width - 52),
                        top: _scenesTop + (_sceneH - 44) / 2,
                        child: Material(
                          color: Colors.white,
                          borderRadius: BorderRadius.circular(8),
                          child: InkWell(
                            onTap: widget.onAddPhotos,
                            borderRadius: BorderRadius.circular(8),
                            child: const SizedBox(width: 44, height: 44, child: Icon(Icons.add, color: Colors.black)),
                          ),
                        ),
                      );
                    },
                  ),
                ],
              ),
            ),
          ),
        );
      },
    );
  }
}

class _TimelinePainter extends CustomPainter {
  _TimelinePainter(this.s, this.lanes, Listenable repaint) : super(repaint: repaint);
  final _TimelineState s;
  final List<int> lanes;

  EditorController get c => s.c;

  void _label(Canvas canvas, String text, Offset at, {double size = 11, Color color = Colors.white, double? maxWidth, bool bold = false}) {
    final tp = TextPainter(
      text: TextSpan(
        text: text,
        style: TextStyle(fontSize: size, color: color, fontWeight: bold ? FontWeight.w600 : null),
      ),
      textDirection: TextDirection.ltr,
      maxLines: 1,
      ellipsis: '…',
    )..layout(maxWidth: maxWidth ?? 400);
    tp.paint(canvas, at);
  }

  void _handles(Canvas canvas, Rect r) {
    final paint = Paint()..color = Colors.white;
    final rr = RRect.fromRectAndRadius(r, const Radius.circular(6));
    canvas.drawRRect(
      rr,
      Paint()
        ..color = Colors.white
        ..style = PaintingStyle.stroke
        ..strokeWidth = 2.5,
    );
    for (final x in [r.left, r.right - _handle]) {
      final h = RRect.fromRectAndRadius(Rect.fromLTWH(x, r.top, _handle, r.height), const Radius.circular(5));
      canvas.drawRRect(h, paint);
      final mid = x + _handle / 2;
      canvas.drawLine(
        Offset(mid, r.center.dy - 7),
        Offset(mid, r.center.dy + 7),
        Paint()
          ..color = Colors.black54
          ..strokeWidth = 2,
      );
    }
  }

  @override
  void paint(Canvas canvas, Size size) {
    final p = c.project;
    final w = size.width;
    final pxPerMs = s._pxPerMs;
    final visible = Rect.fromLTWH(0, 0, w, size.height);
    canvas.clipRect(visible);

    // Ruler: a label every 1/2/5/10… seconds depending on zoom.
    final steps = [500, 1000, 2000, 5000, 10000, 30000, 60000];
    final step = steps.firstWhere((st) => st * pxPerMs >= 70, orElse: () => 60000);
    final first = (s._ms(0) ~/ step) * step;
    for (var t = math.max(0, first); s._x(t) < w; t += step) {
      final x = s._x(t);
      canvas.drawLine(Offset(x, 14), Offset(x, 20), Paint()..color = Colors.white38);
      _label(canvas, formatTime(t), Offset(x + 3, 2), size: 10, color: Colors.white54);
    }

    // Scenes.
    var start = 0;
    final sceneTop = s._scenesTop;
    for (var i = 0; i < p.scenes.length; i++) {
      final scene = p.scenes[i];
      final d = scene['duration_ms'] as int;
      final lyricNumber = p.lyrics.indexWhere((l) => l['start_ms'] == start && l['end_ms'] == start + d) + 1;
      final r = Rect.fromLTWH(s._x(start) + 1, sceneTop, d * pxPerMs - 2, _sceneH);
      start += d;
      if (r.right < 0 || r.left > w) continue;
      final rr = RRect.fromRectAndRadius(r, const Radius.circular(6));
      canvas.save();
      canvas.clipRRect(rr);
      final empty = isEmptyScene(scene);
      canvas.drawRect(r, Paint()..color = empty ? bg : sceneColor);
      if (empty) {
        // An empty slot: outlined, with a "+" to fill it.
        canvas.drawRRect(
          rr.deflate(1),
          Paint()
            ..color = Colors.white24
            ..style = PaintingStyle.stroke
            ..strokeWidth = 1.5,
        );
        if (r.width > 24) _label(canvas, '+', Offset(r.center.dx - 6, r.top + 8), size: 20, color: Colors.white54);
      }
      final cells = (scene['cells'] as List).cast<Json>();
      final pics = [for (final cell in cells) p.mediaById(cell['media'] as int?)?['path'] as String?].whereType<String>().toList();
      if (pics.isNotEmpty) {
        // Repeat thumbnails along the clip, cycling through its pictures.
        var x = r.left;
        var k = 0;
        while (x < r.right && x < w) {
          final img = Thumbs.instance.get(pics[k % pics.length]);
          const tw = _sceneH * 0.8;
          if (x + tw > 0 && img != null) {
            final src = _cover(img.width.toDouble(), img.height.toDouble(), tw / _sceneH);
            canvas.drawImageRect(img, src, Rect.fromLTWH(x, r.top, tw, _sceneH), Paint()..filterQuality = FilterQuality.low);
          }
          x += tw;
          k++;
        }
      }
      if (r.width > 46) {
        canvas.drawRect(Rect.fromLTWH(r.left, r.bottom - 16, r.width, 16), Paint()..color = Colors.black54);
        final tmpl = scene['template'] as String;
        final inset = c.sel == Sel.scene && c.scene == i ? _handle + 4 : 4.0;
        _label(
          canvas,
          empty
              ? '${lyricNumber > 0 ? 'SRT $lyricNumber · 빈 곳' : '가사 없음 · 빈 곳'} · ${formatSeconds(d)}'
              : '${lyricNumber > 0 ? 'SRT $lyricNumber · ' : ''}${formatSeconds(d)}${tmpl == 'Single' ? '' : ' · ${templates[tmpl]}'}',
          Offset(r.left + inset, r.bottom - 15),
          size: 10,
          maxWidth: math.max(4, r.width - inset * 2),
        );
      }
      canvas.restore();
      final tr = (scene['transition'] as Json?)?['kind'];
      if (i > 0 && tr != null && tr != 'None') {
        final cx = r.left - 1;
        canvas.drawCircle(Offset(cx, r.center.dy), 7, Paint()..color = Colors.white);
        canvas.drawLine(
          Offset(cx - 3, r.center.dy),
          Offset(cx + 3, r.center.dy),
          Paint()
            ..color = Colors.black
            ..strokeWidth = 1.5,
        );
      }
      if (c.sel == Sel.scene && c.scene == i) _handles(canvas, r);
    }

    // Where a dragged tray photo would be inserted.
    final cut = c.timelineDrop.value;
    if (cut != null) {
      final x = s._x(p.sceneStart(cut));
      final mark = Paint()..color = accent;
      canvas.drawRRect(RRect.fromRectAndRadius(Rect.fromLTWH(x - 2.5, sceneTop - 4, 5, _sceneH + 8), const Radius.circular(3)), mark);
      canvas.drawCircle(Offset(x, sceneTop + _sceneH / 2), 13, mark);
      _label(canvas, '+', Offset(x - 5, sceneTop + _sceneH / 2 - 11), size: 18, bold: true);
    }

    // A range of scenes chosen by long-press and drag: one frame around all of them.
    final chosen = c.range;
    if (chosen != null) {
      final left = s._x(p.sceneStart(chosen.$1));
      final right = s._x(p.sceneStart(chosen.$2 + 1));
      final r = Rect.fromLTRB(left, sceneTop, right, sceneTop + _sceneH);
      canvas.drawRRect(RRect.fromRectAndRadius(r, const Radius.circular(6)), Paint()..color = const Color(0x557C5CFF));
      canvas.drawRRect(
        RRect.fromRectAndRadius(r, const Radius.circular(6)),
        Paint()
          ..color = Colors.white
          ..style = PaintingStyle.stroke
          ..strokeWidth = 3,
      );
      final n = chosen.$2 - chosen.$1 + 1;
      _label(canvas, '$n개 선택', Offset(math.max(left, 0) + 6, sceneTop + 4), size: 12, bold: true);
    }

    // Music with its waveform.
    final range = p.audioRange();
    final a = p.audio;
    final audioTop = s._audioTop;
    if (range != null && a != null) {
      final r = Rect.fromLTRB(s._x(range.$1), audioTop, s._x(range.$2), audioTop + _audioH);
      final rr = RRect.fromRectAndRadius(r, const Radius.circular(6));
      canvas.save();
      canvas.clipRRect(rr);
      canvas.drawRect(r, Paint()..color = audioColor);
      final peaks = c.peaks;
      if (peaks.isNotEmpty) {
        final wave = Paint()..color = Colors.white.withValues(alpha: 0.55);
        final barMs = math.max(c.peakMs, (3 / pxPerMs).round());
        for (var x = math.max(r.left, 0.0); x < math.min(r.right, w); x += 3) {
          final t = p.audioSourceAt(s._ms(x))?.$2;
          if (t == null) continue;
          var peak = 0;
          for (var b = t ~/ c.peakMs; b <= (t + barMs) ~/ c.peakMs && b < peaks.length; b++) {
            if (b >= 0) peak = math.max(peak, peaks[b]);
          }
          final h = peak / 255 * (_audioH - 10);
          canvas.drawRect(Rect.fromLTWH(x, r.center.dy - h / 2, 2, math.max(1, h)), wave);
        }
      }
      // Cuts between kept parts.
      final parts = p.audioParts();
      for (var i = 1; i < parts.length; i++) {
        final x = s._x(p.audioPartStart(i));
        canvas.drawRect(Rect.fromLTWH(x - 1.5, r.top, 3, r.height), Paint()..color = bg);
      }
      _label(canvas, '♪ ${p.audioMedia()?['name'] ?? ''}', Offset(math.max(r.left, 0) + 6, r.top + 2), size: 10, maxWidth: math.max(10, r.width - 12));
      canvas.restore();
      if (c.sel == Sel.audio) {
        // The whole music with trim handles; the chosen part outlined inside it.
        _handles(canvas, r);
        final parts = p.audioParts();
        if (parts.length > 1 && c.audioPart < parts.length) {
          final from = p.audioPartStart(c.audioPart);
          final part = Rect.fromLTRB(s._x(from), audioTop + 3, s._x(from + parts[c.audioPart].$2 - parts[c.audioPart].$1), audioTop + _audioH - 3);
          canvas.drawRect(
            part,
            Paint()
              ..color = const Color(0xFFFFD54F)
              ..style = PaintingStyle.stroke
              ..strokeWidth = 2,
          );
        }
      }
    } else {
      _label(canvas, '♪ 음악 없음', Offset(w / 2 + 8, audioTop + 12), size: 11, color: Colors.white30);
    }

    // Lyrics.
    final lyricTop = s._lyricsTop;
    for (var i = 0; i < p.lyrics.length; i++) {
      final l = p.lyrics[i];
      final r = Rect.fromLTRB(s._x(l['start_ms'] as int) + 0.5, lyricTop, s._x(l['end_ms'] as int) - 0.5, lyricTop + _laneH);
      if (r.right < 0 || r.left > w) continue;
      final rr = RRect.fromRectAndRadius(r, const Radius.circular(4));
      canvas.drawRRect(rr, Paint()..color = lyricColor);
      _label(canvas, l['text'] as String, Offset(r.left + 4, r.top + 6), size: 11, maxWidth: math.max(4, r.width - 8));
      if (c.sel == Sel.lyric && c.lyric == i) _handles(canvas, r);
    }
    if (p.lyrics.isEmpty) _label(canvas, '가사 없음', Offset(w / 2 + 8, lyricTop + 6), size: 11, color: Colors.white30);

    // Texts and stickers.
    final overlayTop = s._overlaysTop;
    for (var i = 0; i < p.overlays.length; i++) {
      final o = p.overlays[i];
      final top = overlayTop + lanes[i] * _laneH;
      final r = Rect.fromLTRB(s._x(o['start_ms'] as int) + 0.5, top + 1, s._x(o['end_ms'] as int) - 0.5, top + _laneH - 1);
      if (r.right < 0 || r.left > w) continue;
      canvas.drawRRect(RRect.fromRectAndRadius(r, const Radius.circular(4)), Paint()..color = overlayColor);
      final text = o['text'] as String?;
      final name = text ?? (p.mediaById(o['media'] as int?)?['name'] as String? ?? '스티커');
      _label(canvas, '${text != null ? 'T' : '★'} $name', Offset(r.left + 4, r.top + 5), size: 11, maxWidth: math.max(4, r.width - 8));
      if (c.sel == Sel.overlay && c.overlay == o['id']) _handles(canvas, r);
    }

    // Playhead.
    final mid = w / 2;
    canvas.drawLine(
      Offset(mid, 0),
      Offset(mid, size.height),
      Paint()
        ..color = Colors.white
        ..strokeWidth = 2,
    );
    canvas.drawCircle(Offset(mid, 3), 4, Paint()..color = Colors.white);
  }

  /// Source rect of an image cropped to [aspect] (w / h), centred.
  Rect _cover(double iw, double ih, double aspect) {
    if (iw / ih > aspect) {
      final cw = ih * aspect;
      return Rect.fromLTWH((iw - cw) / 2, 0, cw, ih);
    }
    final ch = iw / aspect;
    return Rect.fromLTWH(0, (ih - ch) / 2, iw, ch);
  }

  @override
  bool shouldRepaint(_TimelinePainter old) => true;
}
