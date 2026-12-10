// Start screen: new project (pick a frame shape) and the saved projects.

import 'dart:convert';
import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import 'editor/controller.dart';
import 'editor/editor_page.dart';
import 'engine.dart';
import 'model.dart';
import 'platform.dart';
import 'theme.dart';

class HomePage extends StatefulWidget {
  const HomePage({super.key, required this.engine});
  final Engine engine;

  @override
  State<HomePage> createState() => _HomePageState();
}

class _Saved {
  _Saved(this.dir, this.meta);
  final Directory dir;
  final Json meta;
  String get name => (meta['name'] as String?) ?? '새 프로젝트';
  int get updated => (meta['updated'] as int?) ?? 0;
}

class _HomePageState extends State<HomePage> {
  List<_Saved> _projects = [];
  final Stopwatch _exitWindow = Stopwatch();
  static const _exitDelay = Duration(seconds: 2);

  void _handleBack(bool didPop, Object? result) {
    if (didPop || !mounted) return;
    if (_chosen.isNotEmpty) {
      setState(() => _chosen = {});
      _exitWindow.stop();
      _exitWindow.reset();
      return;
    }
    if (_exitWindow.isRunning && _exitWindow.elapsed < _exitDelay) {
      _exitWindow.stop();
      _exitWindow.reset();
      ScaffoldMessenger.of(context).removeCurrentSnackBar();
      SystemNavigator.pop();
      return;
    }
    _exitWindow.reset();
    _exitWindow.start();
    ScaffoldMessenger.of(context)
      ..removeCurrentSnackBar()
      ..showSnackBar(const SnackBar(
        content: Text('뒤로가기를 한 번 더 누르면 종료됩니다.'),
        duration: _exitDelay,
      ));
  }


  /// Projects chosen with a long press, to delete several at once.
  Set<String> _chosen = {};

  void _toggle(_Saved p) => setState(() => _chosen = _chosen.contains(p.dir.path) ? (_chosen.toSet()..remove(p.dir.path)) : {..._chosen, p.dir.path});

  Future<void> _deleteChosen() async {
    final ok = await confirm(context, '프로젝트 ${_chosen.length}개를 삭제할까요?', '삭제');
    if (!ok) return;
    for (final p in _projects.where((p) => _chosen.contains(p.dir.path))) {
      p.dir.deleteSync(recursive: true);
    }
    setState(() => _chosen = {});
    _load();
  }

  Directory? _root;

  @override
  void initState() {
    super.initState();
    _load();
    _resume();
  }

  /// Once per app start, carries on with the last project (like MV Pocket);
  /// back from the editor shows this list.
  static bool _resumed = false;

  Future<void> _resume() async {
    if (_resumed) return;
    _resumed = true;
    final last = (await Native.settings())['last_project'] as String?;
    if (last == null || !File('$last/project.mvproj').existsSync() || !mounted) return;
    await _open(Directory(last));
  }

  Future<void> _load() async {
    final root = Directory('${await Native.filesDir()}/projects')..createSync(recursive: true);
    final list = <_Saved>[];
    for (final d in root.listSync().whereType<Directory>()) {
      final meta = File('${d.path}/meta.json');
      if (!File('${d.path}/project.mvproj').existsSync()) continue;
      try {
        list.add(_Saved(d, meta.existsSync() ? jsonDecode(meta.readAsStringSync()) as Json : {}));
      } catch (_) {
        list.add(_Saved(d, {}));
      }
    }
    list.sort((a, b) => b.updated.compareTo(a.updated));
    if (!mounted) return;
    setState(() {
      _root = root;
      _projects = list;
    });
  }

  Future<void> _open(Directory dir) async {
    await Native.saveSetting('last_project', dir.path);
    final c = await EditorController.open(widget.engine, dir);
    if (!mounted) return;
    await Navigator.of(context).push(MaterialPageRoute(builder: (_) => EditorPage(controller: c)));
    c.dispose();
    _load();
  }

  Future<void> _create() async {
    final aspect = await showModalBottomSheet<(String, int, int)>(
      context: context,
      builder: (context) => SafeArea(
        child: Padding(
          padding: const EdgeInsets.fromLTRB(16, 8, 16, 16),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              const Padding(
                padding: EdgeInsets.symmetric(vertical: 12),
                child: Text('화면 비율', style: TextStyle(fontSize: 17, fontWeight: FontWeight.w600)),
              ),
              Wrap(
                spacing: 12,
                runSpacing: 12,
                children: [
                  for (final a in aspects)
                    InkWell(
                      onTap: () => Navigator.pop(context, a),
                      borderRadius: BorderRadius.circular(10),
                      child: SizedBox(
                        width: 76,
                        child: Column(
                          children: [
                            SizedBox(
                              height: 64,
                              child: Center(
                                child: AspectRatio(
                                  aspectRatio: a.$2 / a.$3,
                                  child: Container(
                                    decoration: BoxDecoration(
                                      border: Border.all(color: Colors.white70, width: 2),
                                      borderRadius: BorderRadius.circular(4),
                                    ),
                                  ),
                                ),
                              ),
                            ),
                            const SizedBox(height: 6),
                            Text(a.$1),
                            Text(
                              a.$2 > a.$3
                                  ? '유튜브'
                                  : a.$2 == a.$3
                                  ? '인스타 피드'
                                  : a.$2 * 16 == a.$3 * 9
                                  ? '쇼츠·릴스'
                                  : '세로',
                              style: const TextStyle(fontSize: 11, color: Colors.white54),
                            ),
                          ],
                        ),
                      ),
                    ),
                ],
              ),
            ],
          ),
        ),
      ),
    );
    if (aspect == null || _root == null) return;
    final dir = Directory('${_root!.path}/${DateTime.now().millisecondsSinceEpoch}')..createSync(recursive: true);
    await widget.engine.call('new', {'width': aspect.$2, 'height': aspect.$3});
    final c = await EditorController.open(widget.engine, dir);
    await c.save();
    await Native.saveSetting('last_project', dir.path);
    if (!mounted) return;
    await Navigator.of(context).push(MaterialPageRoute(builder: (_) => EditorPage(controller: c)));
    c.dispose();
    _load();
  }

  Future<void> _menu(_Saved p) async {
    final action = await showModalBottomSheet<String>(
      context: context,
      builder: (context) => SafeArea(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            ListTile(leading: const Icon(Icons.edit), title: const Text('이름 바꾸기'), onTap: () => Navigator.pop(context, 'rename')),
            ListTile(leading: const Icon(Icons.copy), title: const Text('복제'), onTap: () => Navigator.pop(context, 'copy')),
            ListTile(
              leading: const Icon(Icons.delete_outline, color: Colors.redAccent),
              title: const Text('삭제'),
              onTap: () => Navigator.pop(context, 'delete'),
            ),
          ],
        ),
      ),
    );
    if (!mounted) return;
    switch (action) {
      case 'rename':
        final name = await askText(context, '프로젝트 이름', p.name);
        if (name != null && name.trim().isNotEmpty) {
          p.meta['name'] = name.trim();
          File('${p.dir.path}/meta.json').writeAsStringSync(jsonEncode(p.meta));
        }
      case 'copy':
        final dir = Directory('${_root!.path}/${DateTime.now().millisecondsSinceEpoch}')..createSync();
        for (final f in p.dir.listSync().whereType<File>()) {
          f.copySync('${dir.path}/${f.uri.pathSegments.last}');
        }
        final meta = {...p.meta, 'name': '${p.name} 복사본', 'updated': DateTime.now().millisecondsSinceEpoch};
        File('${dir.path}/meta.json').writeAsStringSync(jsonEncode(meta));
      case 'delete':
        final ok = await confirm(context, '"${p.name}"을(를) 삭제할까요?', '삭제');
        if (ok) p.dir.deleteSync(recursive: true);
    }
    _load();
  }

  @override
  Widget build(BuildContext context) {
    return PopScope<Object?>(
      canPop: false,
      onPopInvokedWithResult: _handleBack,
      child: Scaffold(
        appBar: _chosen.isEmpty
            ? AppBar(
                title: const Text('MV Tool', style: TextStyle(fontWeight: FontWeight.w700)),
              )
            : AppBar(
                leading: IconButton(icon: const Icon(Icons.close), onPressed: () => setState(() => _chosen = {})),
                title: Text('${_chosen.length}개 선택'),
                actions: [
                  TextButton(onPressed: () => setState(() => _chosen = {for (final p in _projects) p.dir.path}), child: const Text('전체')),
                  IconButton(tooltip: '삭제', icon: const Icon(Icons.delete_outline), onPressed: _deleteChosen),
                ],
              ),
        body: CustomScrollView(
          slivers: [
            SliverToBoxAdapter(
              child: Padding(
                padding: const EdgeInsets.fromLTRB(16, 8, 16, 20),
                child: Material(
                  color: accent,
                  borderRadius: BorderRadius.circular(14),
                  child: InkWell(
                    borderRadius: BorderRadius.circular(14),
                    onTap: _create,
                    child: const SizedBox(
                      height: 96,
                      child: Row(
                        mainAxisAlignment: MainAxisAlignment.center,
                        children: [
                          Icon(Icons.add_circle_outline, size: 30, color: Colors.white),
                          SizedBox(width: 10),
                          Text(
                            '새 프로젝트',
                            style: TextStyle(fontSize: 19, fontWeight: FontWeight.w700, color: Colors.white),
                          ),
                        ],
                      ),
                    ),
                  ),
                ),
              ),
            ),
            if (_projects.isNotEmpty)
              const SliverToBoxAdapter(
                child: Padding(
                  padding: EdgeInsets.fromLTRB(16, 0, 16, 8),
                  child: Text('내 프로젝트', style: TextStyle(fontSize: 15, color: Colors.white70)),
                ),
              ),
            if (_projects.isEmpty)
              const SliverFillRemaining(
                hasScrollBody: false,
                child: Center(
                  child: Text(
                    '사진을 고르고 음악을 넣으면\n자동으로 뮤직비디오가 됩니다',
                    textAlign: TextAlign.center,
                    style: TextStyle(color: Colors.white54, height: 1.6),
                  ),
                ),
              ),
            SliverList.builder(
              itemCount: _projects.length,
              itemBuilder: (context, i) {
                final p = _projects[i];
                final thumb = p.meta['thumb'] as String?;
                final ms = (p.meta['duration_ms'] as int?) ?? 0;
                final when = DateTime.fromMillisecondsSinceEpoch(p.updated);
                return ListTile(
                  contentPadding: const EdgeInsets.symmetric(horizontal: 16, vertical: 4),
                  leading: ClipRRect(
                    borderRadius: BorderRadius.circular(8),
                    child: SizedBox(
                      width: 56,
                      height: 56,
                      child: thumb != null && File(thumb).existsSync()
                          ? Image.file(File(thumb), fit: BoxFit.cover, cacheWidth: 168)
                          : Container(
                              color: panel,
                              child: const Icon(Icons.movie_outlined, color: Colors.white38),
                            ),
                    ),
                  ),
                  title: Text(p.name, maxLines: 1, overflow: TextOverflow.ellipsis),
                  subtitle: Text(
                    '${formatTime(ms)} · ${when.month}월 ${when.day}일 ${when.hour}:${when.minute.toString().padLeft(2, '0')}',
                    style: const TextStyle(color: Colors.white54, fontSize: 12),
                  ),
                  selected: _chosen.contains(p.dir.path),
                  trailing: _chosen.isEmpty
                      ? IconButton(icon: const Icon(Icons.more_vert), onPressed: () => _menu(p))
                      : Checkbox(value: _chosen.contains(p.dir.path), onChanged: (_) => _toggle(p)),
                  onTap: () => _chosen.isEmpty ? _open(p.dir) : _toggle(p),
                  onLongPress: () => _toggle(p),
                );
              },
            ),
          ],
        ),
      ),
    );
  }
}
