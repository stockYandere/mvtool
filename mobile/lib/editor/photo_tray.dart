// The photo tray under the preview: photos of the project that sit in no cell.
// Swipe sideways to scroll. Drag a photo up onto a cell of the preview (an
// occupied cell swaps, its photo comes back to the tray) or down onto the
// timeline (a new scene at that cut). A tap fills the next empty cell.
// Long-press and drag sideways chooses several photos; dragging one of them
// (or [넣기]) then places them all, in the order they were chosen.

import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../drag_select.dart';
import '../model.dart';
import '../theme.dart';
import 'controller.dart';

const _thumb = 60.0;
const _step = _thumb + 6;
const _pad = 4.0;

class PhotoTray extends StatefulWidget {
  const PhotoTray({super.key, required this.c, required this.onAdd});
  final EditorController c;
  final VoidCallback onAdd;

  static const height = 76.0;

  @override
  State<PhotoTray> createState() => _PhotoTrayState();
}

class _PhotoTrayState extends State<PhotoTray> {
  final _scroll = ScrollController();
  List<int> _dragBase = [];
  bool _dragRemoving = false;

  EditorController get c => widget.c;

  @override
  void dispose() {
    _scroll.dispose();
    super.dispose();
  }

  int? _photoAt(Offset local) {
    final ids = c.tray;
    if (ids.isEmpty) return null;
    return ((local.dx + _scroll.offset - _pad) / _step).floor().clamp(0, ids.length - 1);
  }

  void _dragStart(int i) {
    if (c.playing) c.pause();
    _dragBase = List.of(c.traySelection);
    _dragRemoving = _dragBase.contains(c.tray[i]);
    _dragTo(i, i);
  }

  void _dragTo(int anchor, int i) => c.selectTray(dragSelection(_dragBase, c.tray, anchor, i, _dragRemoving));

  @override
  Widget build(BuildContext context) {
    final ids = c.tray;
    final chosen = c.traySelection;
    return SizedBox(
      height: PhotoTray.height,
      child: Row(
        children: [
          Padding(
            padding: const EdgeInsets.fromLTRB(8, 8, 4, 8),
            child: chosen.isEmpty
                ? Material(
                    color: panel,
                    borderRadius: BorderRadius.circular(8),
                    child: InkWell(
                      onTap: widget.onAdd,
                      borderRadius: BorderRadius.circular(8),
                      child: const SizedBox(width: 56, height: 60, child: Icon(Icons.add, size: 28)),
                    ),
                  )
                : SizedBox(
                    width: 56,
                    height: 60,
                    child: Column(
                      children: [
                        Expanded(
                          child: Material(
                            color: accent,
                            borderRadius: BorderRadius.circular(8),
                            child: InkWell(
                              onTap: () => placeTrayPhotos(context, c, chosen),
                              borderRadius: BorderRadius.circular(8),
                              child: Center(
                                child: Text('넣기 ${chosen.length}', style: const TextStyle(fontSize: 12, fontWeight: FontWeight.w700)),
                              ),
                            ),
                          ),
                        ),
                        InkWell(
                          onTap: () => c.selectTray(const []),
                          child: const Padding(
                            padding: EdgeInsets.only(top: 2),
                            child: Text('해제', style: TextStyle(fontSize: 11, color: Colors.white70)),
                          ),
                        ),
                      ],
                    ),
                  ),
          ),
          Expanded(
            child: ids.isEmpty
                ? const Padding(
                    padding: EdgeInsets.symmetric(horizontal: 8),
                    child: Align(
                      alignment: Alignment.centerLeft,
                      child: Text('[+]로 사진을 모아 두고, 위로 끌어 칸에 넣으세요.\n칸에서 빠진 사진도 여기로 돌아옵니다.', style: TextStyle(fontSize: 12, color: Colors.white54, height: 1.4)),
                    ),
                  )
                : DragSelect(
                    axis: Axis.horizontal,
                    scroll: _scroll,
                    indexAt: _photoAt,
                    onStart: _dragStart,
                    onRange: _dragTo,
                    child: ListView.builder(
                      controller: _scroll,
                      scrollDirection: Axis.horizontal,
                      padding: const EdgeInsets.symmetric(horizontal: _pad, vertical: 8),
                      itemCount: ids.length,
                      itemBuilder: (context, i) {
                        final m = c.project.mediaById(ids[i]);
                        if (m == null) return const SizedBox(width: _step);
                        return _TrayPhoto(key: ValueKey(ids[i]), c: c, media: ids[i], path: m['path'] as String);
                      },
                    ),
                  ),
          ),
        ],
      ),
    );
  }
}

/// Puts tray photos into the scene on screen: its first empty cell onwards (the
/// rest become scenes of its layout after it), or else as new scenes right after it.
Future<void> placeTrayPhotos(BuildContext context, EditorController c, List<int> ids) async {
  if (c.playing) c.pause();
  void error(String e) {
    if (context.mounted) toast(context, e);
  }

  final p = c.project;
  final i = p.sceneAt(c.playhead.value);
  if (i == null) {
    await _insert(c, ids, 0, error);
  } else {
    final scene = p.scenes[i];
    final cells = (scene['cells'] as List).cast<Json>();
    final n = templateCells[scene['template']] ?? 1;
    final empty = List.generate(n, (k) => k).where((k) => k >= cells.length || cells[k]['media'] == null).firstOrNull;
    if (empty != null) {
      await c.tryRun('tray_fill', {'media': ids, 'scene': i, 'cell': empty}, error);
    } else {
      await _insert(c, ids, i + 1, error);
    }
  }
  c.selectTray(const []);
}

/// New one-photo scenes at cut [at]; the playhead moves onto the first.
Future<void> _insert(EditorController c, List<int> ids, int at, void Function(String) error) async {
  final i = await c.tryRun('tray_insert', {'media': ids, 'at': at}, error);
  if (i is int) c.seek(c.project.sceneStart(i));
}

class _TrayPhoto extends StatefulWidget {
  const _TrayPhoto({super.key, required this.c, required this.media, required this.path});
  final EditorController c;
  final int media;
  final String path;

  @override
  State<_TrayPhoto> createState() => _TrayPhotoState();
}

class _TrayPhotoState extends State<_TrayPhoto> {
  OverlayEntry? _ghost;
  final _finger = ValueNotifier<Offset>(Offset.zero);
  List<int> _carry = const [];

  EditorController get c => widget.c;

  Widget _image(double size) => ClipRRect(
    borderRadius: BorderRadius.circular(6),
    child: SizedBox(
      width: size,
      height: size,
      child: Image.file(
        File(widget.path),
        fit: BoxFit.cover,
        cacheWidth: 180,
        gaplessPlayback: true,
        errorBuilder: (_, _, _) => const ColoredBox(color: panel, child: Icon(Icons.broken_image_outlined)),
      ),
    ),
  );

  void _pick(Offset at) {
    if (c.playing) c.pause();
    HapticFeedback.selectionClick();
    // A chosen photo carries all the chosen ones with it.
    final chosen = c.traySelection;
    _carry = chosen.contains(widget.media) ? List.of(chosen) : [widget.media];
    _finger.value = at;
    final count = _carry.length;
    _ghost = OverlayEntry(
      builder: (_) => ValueListenableBuilder<Offset>(
        valueListenable: _finger,
        builder: (_, p, child) => Positioned(left: p.dx - 36, top: p.dy - 60, child: child!),
        child: IgnorePointer(
          child: Opacity(
            opacity: 0.9,
            child: Badge(
              isLabelVisible: count > 1,
              label: Text('$count'),
              backgroundColor: accent,
              child: DecoratedBox(
                decoration: BoxDecoration(
                  borderRadius: BorderRadius.circular(8),
                  boxShadow: const [BoxShadow(color: Colors.black54, blurRadius: 12)],
                  border: Border.all(color: Colors.white, width: 2),
                ),
                child: _image(72),
              ),
            ),
          ),
        ),
      ),
    );
    Overlay.of(context).insert(_ghost!);
    setState(() {});
  }

  void _move(Offset at) {
    _finger.value = at;
    // The fingertip, not the photo's centre, decides the target: a cell of the
    // preview, or else a cut on the timeline.
    final cell = c.cellAt(at);
    c.dropTarget.value = cell;
    c.timelineDrop.value = cell == null ? c.dropCutAt(at) : null;
  }

  void _error(String e) {
    if (mounted) toast(context, e);
  }

  Future<void> _drop() async {
    final target = c.dropTarget.value;
    final cut = c.timelineDrop.value;
    final carry = _carry;
    _clear();
    if (target != null) {
      if (carry.length == 1) {
        await c.tryRun('tray_place', {'media': carry.first, 'scene': target.$1, 'cell': target.$2}, _error);
      } else {
        await c.tryRun('tray_fill', {'media': carry, 'scene': target.$1, 'cell': target.$2}, _error);
      }
    } else if (cut != null) {
      await _insert(c, carry, cut, _error);
    } else {
      return;
    }
    if (carry.length > 1) c.selectTray(const []);
  }

  /// With photos chosen, a tap adds or removes this one; otherwise it places it.
  void _tap() {
    final chosen = c.traySelection;
    if (chosen.isNotEmpty) {
      c.selectTray(chosen.contains(widget.media) ? chosen.where((x) => x != widget.media).toList() : [...chosen, widget.media]);
    } else {
      placeTrayPhotos(context, c, [widget.media]);
    }
  }

  void _clear() {
    _ghost?.remove();
    _ghost = null;
    c.dropTarget.value = null;
    c.timelineDrop.value = null;
    if (mounted) setState(() {});
  }

  @override
  void dispose() {
    _ghost?.remove();
    _ghost = null;
    _finger.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final n = c.traySelection.indexOf(widget.media);
    final carried = _ghost != null;
    return GestureDetector(
      // Vertical drags win over the list's sideways scroll only when the finger
      // moves more up/down than sideways; then the photo is picked at once.
      onTap: _tap,
      onVerticalDragStart: (d) => _pick(d.globalPosition),
      onVerticalDragUpdate: (d) => _move(d.globalPosition),
      onVerticalDragEnd: (_) => _drop(),
      onVerticalDragCancel: _clear,
      child: Padding(
        padding: const EdgeInsets.only(right: _step - _thumb),
        child: Opacity(
          opacity: carried ? 0.3 : 1,
          child: Stack(
            children: [
              _image(_thumb),
              if (n >= 0) ...[
                Positioned.fill(
                  child: DecoratedBox(
                    decoration: BoxDecoration(
                      color: const Color(0x557C5CFF),
                      borderRadius: BorderRadius.circular(6),
                      border: Border.all(color: accent, width: 2),
                    ),
                  ),
                ),
                Positioned(
                  top: 3,
                  right: 3,
                  child: CircleAvatar(
                    radius: 9,
                    backgroundColor: accent,
                    child: Text(
                      '${n + 1}',
                      style: const TextStyle(fontSize: 10, fontWeight: FontWeight.w700, color: Colors.white),
                    ),
                  ),
                ),
              ],
            ],
          ),
        ),
      ),
    );
  }
}
