// Long-press, then drag across items to select them all, like the Gallery app.
// Starting on an item that is already selected unselects instead. Near the
// edges the list scrolls by itself so the selection can keep growing.

import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

/// The selection after dragging from item [a] to item [b] of [items]: [base]
/// plus that run in drag order, or [base] without it when [removing].
List<T> dragSelection<T>(List<T> base, List<T> items, int a, int b, bool removing) {
  final step = b >= a ? 1 : -1;
  final run = [for (var i = a; i != b + step; i += step) items[i]];
  if (removing) return base.where((x) => !run.contains(x)).toList();
  return [...base, ...run.where((x) => !base.contains(x))];
}

class DragSelect extends StatefulWidget {
  const DragSelect({
    super.key,
    required this.child,
    required this.indexAt,
    required this.onStart,
    required this.onRange,
    this.scroll,
    this.axis = Axis.vertical,
  });

  final Widget child;

  /// The item under a point (local to this widget, before scrolling), or null.
  final int? Function(Offset local) indexAt;

  /// The long press landed on item `index`.
  final void Function(int index) onStart;

  /// The finger is now over item `current`; the drag started on `anchor`.
  final void Function(int anchor, int current) onRange;

  /// Scrolled while the finger rests near an edge.
  final ScrollController? scroll;
  final Axis axis;

  @override
  State<DragSelect> createState() => _DragSelectState();
}

class _DragSelectState extends State<DragSelect> {
  int? _anchor;
  int? _last;
  Offset _finger = Offset.zero;
  Timer? _edge;

  void _start(LongPressStartDetails d) {
    final i = widget.indexAt(d.localPosition);
    if (i == null) return;
    HapticFeedback.selectionClick();
    _anchor = i;
    _last = i;
    _finger = d.localPosition;
    widget.onStart(i);
    _edge = Timer.periodic(const Duration(milliseconds: 30), (_) => _autoScroll());
  }

  void _move(LongPressMoveUpdateDetails d) {
    _finger = d.localPosition;
    _update();
  }

  void _update() {
    final anchor = _anchor;
    final i = widget.indexAt(_finger);
    if (anchor == null || i == null || i == _last) return;
    _last = i;
    widget.onRange(anchor, i);
  }

  void _autoScroll() {
    final c = widget.scroll;
    final box = context.findRenderObject() as RenderBox?;
    if (c == null || !c.hasClients || box == null) return;
    final vertical = widget.axis == Axis.vertical;
    final pos = vertical ? _finger.dy : _finger.dx;
    final size = vertical ? box.size.height : box.size.width;
    const edge = 56.0;
    final speed = pos < edge ? pos - edge : (pos > size - edge ? pos - (size - edge) : 0.0);
    if (speed == 0) return;
    final to = (c.offset + speed * 0.4).clamp(0.0, c.position.maxScrollExtent);
    if (to == c.offset) return;
    c.jumpTo(to);
    _update();
  }

  void _end() {
    _edge?.cancel();
    _edge = null;
    _anchor = null;
    _last = null;
  }

  @override
  void dispose() {
    _edge?.cancel();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return GestureDetector(onLongPressStart: _start, onLongPressMoveUpdate: _move, onLongPressEnd: (_) => _end(), onLongPressCancel: _end, child: widget.child);
  }
}
