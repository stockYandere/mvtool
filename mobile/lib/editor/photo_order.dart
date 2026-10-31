// Photo order: every photo of the video (or of a chosen range of scenes) in a
// grid; long-press and drag to move one. The times stay where they are, so a
// video already timed to lyrics or beats keeps its timing; only which photo
// shows in which slot changes.

import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../engine.dart';
import '../model.dart';
import '../theme.dart';
import 'controller.dart';

Future<void> openPhotoOrder(BuildContext context, EditorController c, {int? from, int? to}) async {
  c.pause();
  await Navigator.of(context).push(
    MaterialPageRoute(
      builder: (_) => PhotoOrderPage(c: c, from: from ?? 0, to: to ?? c.project.scenes.length - 1),
    ),
  );
}

class _Item {
  _Item(this.key, this.media);
  final int key;
  final int media;
}

class PhotoOrderPage extends StatefulWidget {
  const PhotoOrderPage({super.key, required this.c, required this.from, required this.to});
  final EditorController c;
  final int from;
  final int to;

  @override
  State<PhotoOrderPage> createState() => _PhotoOrderPageState();
}

class _PhotoOrderPageState extends State<PhotoOrderPage> {
  late List<_Item> _items = _initial();
  int? _dragging;

  EditorController get c => widget.c;

  /// The photos of the scenes, cell by cell, as the video shows them now.
  List<_Item> _initial() {
    final out = <_Item>[];
    for (var s = widget.from; s <= widget.to && s < c.project.scenes.length; s++) {
      for (final cell in (c.project.scenes[s]['cells'] as List).cast<Json>()) {
        final m = cell['media'] as int?;
        if (m != null) out.add(_Item(out.length, m));
      }
    }
    return out;
  }

  bool get _changed {
    final first = _initial();
    for (var i = 0; i < first.length; i++) {
      if (first[i].media != _items[i].media) return true;
    }
    return false;
  }

  void _moveOver(int target) {
    final key = _dragging;
    if (key == null) return;
    final from = _items.indexWhere((x) => x.key == key);
    if (from < 0 || from == target) return;
    setState(() => _items.insert(target, _items.removeAt(from)));
    HapticFeedback.selectionClick();
  }

  Future<void> _apply() async {
    try {
      await c.run('reorder_photos', {
        'from': widget.from,
        'to': widget.to,
        'order': [for (final x in _items) x.media],
      });
    } on EngineError catch (e) {
      if (mounted) toast(context, e.message);
      return;
    }
    if (!mounted) return;
    toast(context, '사진 순서를 바꿨습니다. 시간은 그대로예요');
    Navigator.pop(context);
  }

  Widget _thumb(_Item x, double size) {
    final path = c.project.mediaById(x.media)?['path'] as String?;
    return ClipRRect(
      borderRadius: BorderRadius.circular(6),
      child: SizedBox(
        width: size,
        height: size,
        child: path == null
            ? const ColoredBox(color: panel)
            : Image.file(
                File(path),
                fit: BoxFit.cover,
                cacheWidth: 240,
                gaplessPlayback: true,
                errorBuilder: (_, _, _) => const ColoredBox(color: panel, child: Icon(Icons.broken_image_outlined)),
              ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final whole = widget.from == 0 && widget.to >= c.project.scenes.length - 1;
    return Scaffold(
      appBar: AppBar(
        title: Text(whole ? '사진 순서' : '사진 순서 · 선택한 구간'),
        actions: [
          TextButton(onPressed: () => setState(() => _items = _initial()), child: const Text('처음대로')),
          FilledButton(onPressed: _changed ? _apply : null, child: const Text('적용')),
          const SizedBox(width: 8),
        ],
      ),
      body: Column(
        children: [
          const Padding(
            padding: EdgeInsets.fromLTRB(16, 4, 16, 10),
            child: Text(
              '사진을 꾹 눌러 원하는 자리로 끌어 놓으세요. 각 자리의 시간(가사·박자에 맞춘 길이)은 그대로이고 사진만 바뀝니다.',
              style: TextStyle(color: Colors.white70, fontSize: 13, height: 1.5),
            ),
          ),
          Expanded(
            child: LayoutBuilder(
              builder: (context, box) {
                const columns = 4;
                final size = (box.maxWidth - 8 - 6 * (columns - 1)) / columns;
                return GridView.builder(
                  padding: const EdgeInsets.all(4),
                  gridDelegate: const SliverGridDelegateWithFixedCrossAxisCount(crossAxisCount: columns, crossAxisSpacing: 6, mainAxisSpacing: 6),
                  itemCount: _items.length,
                  itemBuilder: (context, i) {
                    final x = _items[i];
                    final tile = Stack(
                      children: [
                        _thumb(x, size),
                        Positioned(
                          top: 4,
                          left: 4,
                          child: CircleAvatar(
                            radius: 11,
                            backgroundColor: Colors.black54,
                            child: Text('${i + 1}', style: const TextStyle(fontSize: 11, color: Colors.white)),
                          ),
                        ),
                      ],
                    );
                    return DragTarget<int>(
                      onWillAcceptWithDetails: (_) {
                        _moveOver(i);
                        return true;
                      },
                      builder: (context, _, _) => LongPressDraggable<int>(
                        data: x.key,
                        onDragStarted: () {
                          HapticFeedback.mediumImpact();
                          setState(() => _dragging = x.key);
                        },
                        onDragEnd: (_) => setState(() => _dragging = null),
                        feedback: Material(
                          color: Colors.transparent,
                          child: Opacity(opacity: 0.9, child: _thumb(x, size * 1.15)),
                        ),
                        childWhenDragging: Opacity(opacity: 0.25, child: tile),
                        child: _dragging == x.key ? Opacity(opacity: 0.25, child: tile) : tile,
                      ),
                    );
                  },
                );
              },
            ),
          ),
        ],
      ),
    );
  }
}
