// The app's own photo picker: albums first (like the Gallery app), numbered
// multi-select in tap order, select a whole album at once.

import 'dart:async';
import 'dart:typed_data';

import 'package:flutter/material.dart';

import '../drag_select.dart';
import '../platform.dart';
import '../theme.dart';

/// Opens the gallery and returns the chosen photos, already copied into the app.
Future<List<Picked>> pickPhotos(BuildContext context, {bool multiple = true, String title = '사진 선택'}) async {
  final picked = await Navigator.of(context).push<List<Picked>>(
    MaterialPageRoute(
      builder: (_) => GalleryPage(multiple: multiple, title: title),
    ),
  );
  return picked ?? const [];
}

/// Small previews of gallery items, shared by every grid (most recent 400 kept).
class _ThumbCache {
  static final _bytes = <String, Uint8List>{};
  static final _loading = <String, Future<Uint8List?>>{};

  static Uint8List? peek(String uri) => _bytes[uri];

  static Future<Uint8List?> get(String uri) {
    final hit = _bytes[uri];
    if (hit != null) return Future.value(hit);
    return _loading[uri] ??= Native.thumbnail(uri, 256).then((b) {
      _loading.remove(uri);
      if (b != null) {
        _bytes[uri] = b;
        if (_bytes.length > 400) _bytes.remove(_bytes.keys.first);
      }
      return b;
    });
  }
}

class Thumb extends StatelessWidget {
  const Thumb(this.uri, {super.key});
  final String uri;

  @override
  Widget build(BuildContext context) {
    final ready = _ThumbCache.peek(uri);
    if (ready != null) return Image.memory(ready, fit: BoxFit.cover, gaplessPlayback: true);
    return FutureBuilder<Uint8List?>(
      future: _ThumbCache.get(uri),
      builder: (context, snap) => snap.data == null ? const ColoredBox(color: panel) : Image.memory(snap.data!, fit: BoxFit.cover, gaplessPlayback: true),
    );
  }
}

class GalleryPage extends StatefulWidget {
  const GalleryPage({super.key, required this.multiple, required this.title});
  final bool multiple;
  final String title;

  @override
  State<GalleryPage> createState() => _GalleryPageState();
}

class _GalleryPageState extends State<GalleryPage> {
  String? _access;
  List<Album> _albums = [];
  Album? _album;
  List<String> _photos = [];
  final _selected = <String>[];

  // Long-press-and-drag selection over the photo grid.
  final _grid = ScrollController();
  double _gridWidth = 0;
  List<String> _dragBase = [];
  bool _dragRemoving = false;

  static const _columns = 4;
  static const _gap = 2.0;

  /// The photo under a point of the grid (the last one below the end).
  int? _photoAt(Offset local) {
    if (_photos.isEmpty || _gridWidth == 0) return null;
    final tile = (_gridWidth - _gap * 2 - _gap * (_columns - 1)) / _columns;
    final col = ((local.dx - _gap) / (tile + _gap)).floor().clamp(0, _columns - 1);
    final row = ((local.dy + _grid.offset - _gap) / (tile + _gap)).floor();
    if (row < 0) return 0;
    return (row * _columns + col).clamp(0, _photos.length - 1);
  }

  void _dragStart(int i) {
    _dragBase = List.of(_selected);
    _dragRemoving = _selected.contains(_photos[i]);
    _dragTo(i, i);
  }

  void _dragTo(int anchor, int i) => setState(() {
    final next = dragSelection(_dragBase, _photos, anchor, i, _dragRemoving);
    _selected
      ..clear()
      ..addAll(next);
  });

  @override
  void dispose() {
    _grid.dispose();
    super.dispose();
  }

  bool _importing = false;

  @override
  void initState() {
    super.initState();
    _load();
  }

  Future<void> _load() async {
    final access = await Native.mediaAccess('images');
    final albums = access == 'denied' ? <Album>[] : await Native.albums();
    if (!mounted) return;
    setState(() {
      _access = access;
      _albums = albums;
    });
  }

  Future<void> _open(Album a) async {
    setState(() {
      _album = a;
      _photos = [];
    });
    final photos = await Native.photos(a.id);
    if (mounted && _album == a) setState(() => _photos = photos);
  }

  void _toggle(String uri) {
    if (!widget.multiple) {
      _finish([uri]);
      return;
    }
    setState(() => _selected.contains(uri) ? _selected.remove(uri) : _selected.add(uri));
  }

  /// Every photo of the open album, oldest first (the order a story is told in).
  void _selectAll() {
    final all = _photos.reversed.where((u) => !_selected.contains(u)).toList();
    setState(() => all.isEmpty ? _selected.removeWhere(_photos.contains) : _selected.addAll(all));
  }

  Future<void> _finish(List<String> uris) async {
    if (uris.isEmpty) return;
    setState(() => _importing = true);
    try {
      final picked = await Native.importImages(uris);
      if (mounted) Navigator.pop(context, picked);
    } catch (e) {
      if (mounted) {
        setState(() => _importing = false);
        toast(context, '사진을 가져오지 못했습니다: $e');
      }
    }
  }

  Future<void> _otherApp() async {
    final picked = await Native.pickImages(multiple: widget.multiple);
    if (picked.isNotEmpty && mounted) Navigator.pop(context, picked);
  }

  @override
  Widget build(BuildContext context) {
    final inAlbum = _album != null;
    return PopScope(
      canPop: !inAlbum && !_importing,
      onPopInvokedWithResult: (didPop, _) {
        if (!didPop && inAlbum && !_importing) setState(() => _album = null);
      },
      child: Scaffold(
        appBar: AppBar(
          title: Text(inAlbum ? _album!.name : widget.title),
          actions: [
            if (inAlbum && widget.multiple && _photos.isNotEmpty)
              TextButton(onPressed: _selectAll, child: Text(_photos.every(_selected.contains) ? '선택 해제' : '전체 선택')),
            if (!inAlbum) TextButton.icon(onPressed: _otherApp, icon: const Icon(Icons.apps, size: 18), label: const Text('다른 앱')),
          ],
        ),
        body: Stack(
          children: [
            _body(),
            if (_importing)
              Positioned.fill(
                child: ColoredBox(
                  color: Colors.black54,
                  child: Center(
                    child: StreamBuilder<(int, int)>(
                      stream: Native.importProgress,
                      builder: (context, snap) => Column(
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          const CircularProgressIndicator(),
                          const SizedBox(height: 14),
                          Text(snap.hasData ? '가져오는 중 ${snap.data!.$1}/${snap.data!.$2}' : '가져오는 중'),
                        ],
                      ),
                    ),
                  ),
                ),
              ),
          ],
        ),
        bottomNavigationBar: widget.multiple && _selected.isNotEmpty ? _selectionBar() : null,
      ),
    );
  }

  Widget _body() {
    if (_access == null) return const Center(child: CircularProgressIndicator());
    if (_access == 'denied') {
      return Center(
        child: Padding(
          padding: const EdgeInsets.all(28),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              const Icon(Icons.photo_library_outlined, size: 48, color: Colors.white54),
              const SizedBox(height: 14),
              const Text('사진을 보여 주려면 사진 접근 권한이 필요합니다.', textAlign: TextAlign.center),
              const SizedBox(height: 18),
              FilledButton(
                onPressed: () async {
                  final a = await Native.mediaAccess('images');
                  if (a == 'denied') await Native.openSettings();
                  _load();
                },
                child: const Text('권한 허용'),
              ),
              TextButton(onPressed: _otherApp, child: const Text('다른 앱에서 고르기')),
            ],
          ),
        ),
      );
    }
    final partial = _access == 'partial'
        ? MaterialBanner(
            content: const Text('허용한 사진만 보입니다'),
            actions: [
              TextButton(
                onPressed: () async {
                  await Native.mediaAccess('images');
                  _load();
                },
                child: const Text('사진 더 허용'),
              ),
            ],
          )
        : null;
    final grid = _album == null ? _albumGrid() : _photoGrid();
    return partial == null
        ? grid
        : Column(
            children: [
              partial,
              Expanded(child: grid),
            ],
          );
  }

  Widget _albumGrid() {
    if (_albums.isEmpty) {
      return const Center(
        child: Text('사진이 없습니다', style: TextStyle(color: Colors.white54)),
      );
    }
    return GridView.builder(
      padding: const EdgeInsets.all(12),
      gridDelegate: const SliverGridDelegateWithFixedCrossAxisCount(crossAxisCount: 3, crossAxisSpacing: 10, mainAxisSpacing: 14, childAspectRatio: 0.7),
      itemCount: _albums.length,
      itemBuilder: (context, i) {
        final a = _albums[i];
        return InkWell(
          onTap: () => _open(a),
          borderRadius: BorderRadius.circular(10),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              AspectRatio(
                aspectRatio: 1,
                child: ClipRRect(borderRadius: BorderRadius.circular(10), child: Thumb(a.cover)),
              ),
              const SizedBox(height: 6),
              Text(a.name, maxLines: 1, overflow: TextOverflow.ellipsis, style: const TextStyle(fontSize: 13)),
              Text('${a.count}', style: const TextStyle(fontSize: 12, color: Colors.white54)),
            ],
          ),
        );
      },
    );
  }

  Widget _photoGrid() {
    if (_photos.isEmpty) return const Center(child: CircularProgressIndicator());
    final grid = GridView.builder(
      controller: _grid,
      padding: const EdgeInsets.all(_gap),
      gridDelegate: const SliverGridDelegateWithFixedCrossAxisCount(crossAxisCount: _columns, crossAxisSpacing: _gap, mainAxisSpacing: _gap),
      itemCount: _photos.length,
      itemBuilder: (context, i) {
        final uri = _photos[i];
        final n = _selected.indexOf(uri);
        return GestureDetector(
          onTap: () => _toggle(uri),
          child: Stack(
            fit: StackFit.expand,
            children: [
              Thumb(uri),
              if (n >= 0) const ColoredBox(color: Color(0x557C5CFF)),
              if (widget.multiple)
                Positioned(
                  top: 5,
                  right: 5,
                  child: Container(
                    width: 24,
                    height: 24,
                    alignment: Alignment.center,
                    decoration: BoxDecoration(
                      shape: BoxShape.circle,
                      color: n >= 0 ? accent : Colors.black26,
                      border: Border.all(color: Colors.white, width: 1.5),
                    ),
                    child: n >= 0 ? Text('${n + 1}', style: const TextStyle(fontSize: 12, fontWeight: FontWeight.w700)) : null,
                  ),
                ),
            ],
          ),
        );
      },
    );
    if (!widget.multiple) return grid;
    return LayoutBuilder(
      builder: (context, box) {
        _gridWidth = box.maxWidth;
        return DragSelect(scroll: _grid, indexAt: _photoAt, onStart: _dragStart, onRange: _dragTo, child: grid);
      },
    );
  }

  Widget _selectionBar() {
    return Material(
      color: panel,
      child: SafeArea(
        top: false,
        child: SizedBox(
          height: 76,
          child: Row(
            children: [
              Expanded(
                child: ReorderableListView.builder(
                  scrollDirection: Axis.horizontal,
                  padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 10),
                  itemCount: _selected.length,
                  onReorderItem: (from, to) => setState(() => _selected.insert(to, _selected.removeAt(from))),
                  itemBuilder: (context, i) {
                    final uri = _selected[i];
                    return Padding(
                      key: ValueKey(uri),
                      padding: const EdgeInsets.only(right: 6),
                      child: GestureDetector(
                        onTap: () => setState(() => _selected.remove(uri)),
                        child: ClipRRect(
                          borderRadius: BorderRadius.circular(6),
                          child: SizedBox(
                            width: 56,
                            child: Stack(
                              fit: StackFit.expand,
                              children: [
                                Thumb(uri),
                                const Positioned(top: 2, right: 2, child: Icon(Icons.close, size: 14)),
                              ],
                            ),
                          ),
                        ),
                      ),
                    );
                  },
                ),
              ),
              Padding(
                padding: const EdgeInsets.only(right: 12),
                child: FilledButton(onPressed: () => _finish(List.of(_selected)), child: Text('추가 (${_selected.length})')),
              ),
            ],
          ),
        ),
      ),
    );
  }
}
