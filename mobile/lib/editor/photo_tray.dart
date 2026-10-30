// The photo tray under the preview: photos of the project that sit in no cell.
// Swipe sideways to scroll; drag a photo up onto a cell of the preview to put it
// there (an occupied cell swaps, its photo comes back to the tray).

import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../model.dart';
import '../theme.dart';
import 'controller.dart';

class PhotoTray extends StatelessWidget {
  const PhotoTray({super.key, required this.c, required this.onAdd});
  final EditorController c;
  final VoidCallback onAdd;

  static const height = 76.0;

  @override
  Widget build(BuildContext context) {
    final ids = c.tray;
    return SizedBox(
      height: height,
      child: Row(
        children: [
          Padding(
            padding: const EdgeInsets.fromLTRB(8, 8, 4, 8),
            child: Material(
              color: panel,
              borderRadius: BorderRadius.circular(8),
              child: InkWell(
                onTap: onAdd,
                borderRadius: BorderRadius.circular(8),
                child: const SizedBox(width: 56, height: 60, child: Icon(Icons.add, size: 28)),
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
                : ListView.builder(
                    scrollDirection: Axis.horizontal,
                    padding: const EdgeInsets.symmetric(horizontal: 4, vertical: 8),
                    itemCount: ids.length,
                    itemBuilder: (context, i) {
                      final m = c.project.mediaById(ids[i]);
                      if (m == null) return const SizedBox.shrink();
                      return _TrayPhoto(key: ValueKey(ids[i]), c: c, media: ids[i], path: m['path'] as String);
                    },
                  ),
          ),
        ],
      ),
    );
  }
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
  Offset _start = Offset.zero;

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
    _finger.value = at;
    _ghost = OverlayEntry(
      builder: (_) => ValueListenableBuilder<Offset>(
        valueListenable: _finger,
        builder: (_, p, child) => Positioned(left: p.dx - 36, top: p.dy - 60, child: child!),
        child: IgnorePointer(
          child: Opacity(
            opacity: 0.9,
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
    );
    Overlay.of(context).insert(_ghost!);
    setState(() {});
  }

  void _move(Offset at) {
    _finger.value = at;
    // The fingertip, not the photo's centre, decides the cell.
    c.dropTarget.value = c.cellAt(at);
  }

  Future<void> _drop() async {
    final target = c.dropTarget.value;
    _clear();
    if (target == null) return;
    await c.tryRun('tray_place', {'media': widget.media, 'scene': target.$1, 'cell': target.$2}, (e) {
      if (mounted) toast(context, e);
    });
  }

  void _clear() {
    _ghost?.remove();
    _ghost = null;
    c.dropTarget.value = null;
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
    return GestureDetector(
      // Vertical drags win over the list's sideways scroll only when the finger
      // moves more up/down than sideways; only upward drags pick the photo.
      onVerticalDragStart: (d) => _start = d.globalPosition,
      onVerticalDragUpdate: (d) {
        if (_ghost == null) {
          if (d.globalPosition.dy >= _start.dy) return;
          _pick(d.globalPosition);
        }
        _move(d.globalPosition);
      },
      onVerticalDragEnd: (_) => _ghost == null ? null : _drop(),
      onVerticalDragCancel: _clear,
      child: Padding(
        padding: const EdgeInsets.only(right: 6),
        child: Opacity(opacity: _ghost == null ? 1 : 0.3, child: _image(60)),
      ),
    );
  }
}
