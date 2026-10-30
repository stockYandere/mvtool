// Lyrics: import an SRT file, or paste the words and tap along with the music.

import 'package:flutter/material.dart';

import '../drag_select.dart';
import '../engine.dart';
import '../model.dart';
import '../platform.dart';
import '../theme.dart';
import 'controller.dart';
import 'tools.dart' show SubtitleSheet;

class LyricsPage extends StatefulWidget {
  const LyricsPage({super.key, required this.c});
  final EditorController c;

  @override
  State<LyricsPage> createState() => _LyricsPageState();
}

class _LyricsPageState extends State<LyricsPage> {
  EditorController get c => widget.c;

  // Lines chosen by long-press and drag (indices), to delete several at once.
  List<int> _chosen = [];
  List<int> _dragBase = [];
  bool _dragRemoving = false;
  final _list = ScrollController();
  static const _row = 56.0;

  int? _lineAt(Offset local) {
    final n = c.project.lyrics.length;
    if (n == 0) return null;
    return ((local.dy + _list.offset) / _row).floor().clamp(0, n - 1);
  }

  void _dragStart(int i) {
    _dragBase = List.of(_chosen);
    _dragRemoving = _chosen.contains(i);
    _dragTo(i, i);
  }

  void _dragTo(int anchor, int i) {
    final all = List.generate(c.project.lyrics.length, (k) => k);
    setState(() => _chosen = dragSelection(_dragBase, all, anchor, i, _dragRemoving));
  }

  Future<void> _deleteChosen() async {
    final drop = _chosen.toSet();
    final lyrics = [
      for (final (i, x) in c.project.lyrics.indexed)
        if (!drop.contains(i)) copyJson(x),
    ];
    setState(() => _chosen = []);
    await c.tryRun('set_lyrics', {'lyrics': lyrics});
  }

  @override
  void initState() {
    super.initState();
    c.addListener(_changed);
  }

  @override
  void dispose() {
    c.removeListener(_changed);
    _list.dispose();
    super.dispose();
  }

  void _changed() => setState(() {});

  /// Subtitle and text files only, unless [anyFile] (an .srt the phone doesn't recognise).
  Future<void> _importSrt({bool anyFile = false}) async {
    final f = await Native.pickFile(anyFile ? 'any' : 'text');
    if (f == null) return;
    try {
      final n = await c.run('import_srt', {'path': f.path});
      if (mounted) toast(context, '가사 $n줄을 불러왔습니다');
    } on EngineError catch (e) {
      if (mounted) toast(context, 'SRT를 읽지 못했습니다: ${e.message}');
    }
  }

  Future<void> _tapSync() async {
    if (c.project.audio == null) {
      toast(context, '먼저 음악을 넣어 주세요');
      return;
    }
    await Navigator.of(context).push(MaterialPageRoute(builder: (_) => TapSyncPage(c: c)));
  }

  Future<void> _sync() async {
    final r = await c.tryRun('sync_lyrics', {}, (e) => toast(context, e)) as Json?;
    if (r == null || !mounted) return;
    final left = r['lyrics_left'] as int;
    toast(context, left > 0 ? '가사 ${r['synced']}줄에 맞췄습니다. 사진이 $left장 더 있으면 끝까지 맞춥니다' : '가사에 맞춰 사진이 바뀌도록 했습니다');
  }

  Future<void> _edit(int i) async {
    final l = c.project.lyrics[i];
    final t = await askText(context, '가사 수정', l['text'] as String, true);
    if (t == null) return;
    final lyrics = [for (final x in c.project.lyrics) copyJson(x)];
    lyrics[i]['text'] = t;
    await c.tryRun('set_lyrics', {'lyrics': lyrics});
  }

  void _toggle(int i) => setState(() => _chosen = _chosen.contains(i) ? (_chosen.toList()..remove(i)) : [..._chosen, i]);

  Future<void> _delete(int i) async {
    final lyrics = [for (final x in c.project.lyrics) copyJson(x)]..removeAt(i);
    await c.tryRun('set_lyrics', {'lyrics': lyrics});
  }

  @override
  Widget build(BuildContext context) {
    final lyrics = c.project.lyrics;
    return Scaffold(
      appBar: _chosen.isNotEmpty
          ? AppBar(
              leading: IconButton(icon: const Icon(Icons.close), onPressed: () => setState(() => _chosen = [])),
              title: Text('${_chosen.length}줄 선택'),
              actions: [
                TextButton(onPressed: () => setState(() => _chosen = List.generate(c.project.lyrics.length, (k) => k)), child: const Text('전체')),
                IconButton(tooltip: '삭제', icon: const Icon(Icons.delete_outline), onPressed: _deleteChosen),
              ],
            )
          : AppBar(
              title: const Text('가사'),
              actions: [
                IconButton(
                  tooltip: '자막 모양',
                  icon: const Icon(Icons.text_fields),
                  onPressed: () async {
                    await c.checkpoint();
                    if (!context.mounted) return;
                    showModalBottomSheet<void>(
                      context: context,
                      isScrollControlled: true,
                      builder: (_) => SubtitleSheet(c: c),
                    );
                  },
                ),
              ],
            ),
      body: Column(
        children: [
          Padding(
            padding: const EdgeInsets.fromLTRB(16, 4, 16, 8),
            child: Row(
              children: [
                Expanded(
                  child: OutlinedButton.icon(onPressed: _importSrt, icon: const Icon(Icons.file_open_outlined), label: const Text('SRT 불러오기')),
                ),
                const SizedBox(width: 10),
                Expanded(
                  child: OutlinedButton.icon(onPressed: _tapSync, icon: const Icon(Icons.touch_app_outlined), label: const Text('탭으로 맞추기')),
                ),
              ],
            ),
          ),
          if (lyrics.isEmpty)
            Align(
              alignment: Alignment.centerLeft,
              child: TextButton(
                onPressed: () => _importSrt(anyFile: true),
                child: const Text('SRT 파일이 안 보이면: 모든 파일에서 찾기', style: TextStyle(fontSize: 12)),
              ),
            ),
          Expanded(
            child: lyrics.isEmpty
                ? const Center(
                    child: Text(
                      'SRT 자막 파일을 불러오거나\n가사를 붙여 넣고 노래에 맞춰 탭하세요',
                      textAlign: TextAlign.center,
                      style: TextStyle(color: Colors.white54, height: 1.6),
                    ),
                  )
                : DragSelect(
                    scroll: _list,
                    indexAt: _lineAt,
                    onStart: _dragStart,
                    onRange: _dragTo,
                    child: ListView.builder(
                      controller: _list,
                      itemExtent: _row,
                      itemCount: lyrics.length,
                      itemBuilder: (context, i) {
                        final l = lyrics[i];
                        if (_chosen.isNotEmpty) {
                          final on = _chosen.contains(i);
                          return ListTile(
                            dense: true,
                            selected: on,
                            leading: Checkbox(value: on, onChanged: (_) => _toggle(i)),
                            title: Text(l['text'] as String, maxLines: 1, overflow: TextOverflow.ellipsis),
                            subtitle: Text(formatTime(l['start_ms'] as int, tenths: true)),
                            onTap: () => _toggle(i),
                          );
                        }
                        return Dismissible(
                          key: ValueKey('${l['start_ms']}-$i-${l['text']}'),
                          direction: DismissDirection.endToStart,
                          background: Container(
                            color: Colors.red.shade900,
                            alignment: Alignment.centerRight,
                            padding: const EdgeInsets.only(right: 20),
                            child: const Icon(Icons.delete),
                          ),
                          onDismissed: (_) => _delete(i),
                          child: ListTile(
                            dense: true,
                            leading: TextButton(
                              onPressed: () {
                                c.seek(l['start_ms'] as int);
                                c.select(Sel.lyric, lyric: i);
                                Navigator.pop(context);
                              },
                              child: Text(formatTime(l['start_ms'] as int, tenths: true)),
                            ),
                            title: Text(l['text'] as String, maxLines: 1, overflow: TextOverflow.ellipsis),
                            onTap: () => _edit(i),
                          ),
                        );
                      },
                    ),
                  ),
          ),
          if (lyrics.isNotEmpty && c.project.scenes.isNotEmpty)
            SafeArea(
              top: false,
              child: Padding(
                padding: const EdgeInsets.all(16),
                child: SizedBox(
                  width: double.infinity,
                  height: 48,
                  child: FilledButton.icon(onPressed: _sync, icon: const Icon(Icons.auto_fix_high), label: const Text('가사에 맞춰 사진 바꾸기')),
                ),
              ),
            ),
        ],
      ),
    );
  }
}

/// Paste the words, play the song and tap when each line starts.
class TapSyncPage extends StatefulWidget {
  const TapSyncPage({super.key, required this.c});
  final EditorController c;

  @override
  State<TapSyncPage> createState() => _TapSyncPageState();
}

class _TapSyncPageState extends State<TapSyncPage> with TickerProviderStateMixin {
  EditorController get c => widget.c;
  late final _text = TextEditingController(text: c.project.lyrics.map((l) => l['text']).join('\n'));
  List<String> _lines = [];
  final _taps = <int>[];
  bool _running = false;

  @override
  void dispose() {
    c.pause();
    _text.dispose();
    super.dispose();
  }

  void _start() {
    _lines = _text.text.split('\n').map((l) => l.trim()).where((l) => l.isNotEmpty).toList();
    if (_lines.isEmpty) return;
    _taps.clear();
    c.pause();
    c.seek(c.project.audioRange()?.$1 ?? 0);
    c.play(this);
    setState(() => _running = true);
  }

  Future<void> _tap() async {
    _taps.add(c.playhead.value);
    if (_taps.length >= _lines.length) {
      await _finish();
    } else {
      setState(() {});
    }
  }

  Future<void> _finish() async {
    c.pause();
    if (_taps.isEmpty) {
      setState(() => _running = false);
      return;
    }
    await c.tryRun('lyrics_from_taps', {'lines': _lines.take(_taps.length).toList(), 'taps': _taps});
    if (mounted) Navigator.pop(context);
  }

  @override
  Widget build(BuildContext context) {
    if (!_running) {
      return Scaffold(
        appBar: AppBar(title: const Text('듣고 탭해서 맞추기')),
        body: Padding(
          padding: const EdgeInsets.all(16),
          child: Column(
            children: [
              const Text('가사를 한 줄씩 붙여 넣으세요. [시작]을 누르면 노래가 나오고, 각 줄이 시작될 때마다 큰 버튼을 누르면 됩니다.', style: TextStyle(color: Colors.white70, height: 1.5)),
              const SizedBox(height: 12),
              Expanded(
                child: TextField(
                  controller: _text,
                  maxLines: null,
                  expands: true,
                  textAlignVertical: TextAlignVertical.top,
                  decoration: const InputDecoration(border: OutlineInputBorder(), hintText: '첫 번째 줄\n두 번째 줄\n…'),
                ),
              ),
              const SizedBox(height: 12),
              SafeArea(
                top: false,
                child: SizedBox(
                  width: double.infinity,
                  height: 52,
                  child: FilledButton(onPressed: _start, child: const Text('시작')),
                ),
              ),
            ],
          ),
        ),
      );
    }
    final i = _taps.length;
    return Scaffold(
      appBar: AppBar(
        title: Text('${i + 1} / ${_lines.length}'),
        actions: [TextButton(onPressed: _finish, child: const Text('여기까지 저장'))],
      ),
      body: SafeArea(
        child: Column(
          children: [
            ValueListenableBuilder<int>(
              valueListenable: c.playhead,
              builder: (context, t, _) => Text(formatTime(t, tenths: true), style: const TextStyle(fontSize: 18)),
            ),
            const SizedBox(height: 24),
            if (i > 0) Text(_lines[i - 1], style: const TextStyle(color: Colors.white38)),
            const SizedBox(height: 8),
            Padding(
              padding: const EdgeInsets.symmetric(horizontal: 20),
              child: Text(
                i < _lines.length ? _lines[i] : '',
                textAlign: TextAlign.center,
                style: const TextStyle(fontSize: 24, fontWeight: FontWeight.w700),
              ),
            ),
            const SizedBox(height: 8),
            if (i + 1 < _lines.length) Text(_lines[i + 1], style: const TextStyle(color: Colors.white54)),
            const Spacer(),
            Padding(
              padding: const EdgeInsets.all(24),
              child: SizedBox(
                width: double.infinity,
                height: 160,
                child: FilledButton(
                  onPressed: _tap,
                  style: FilledButton.styleFrom(shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(24))),
                  child: const Text('이 줄 시작!', style: TextStyle(fontSize: 22)),
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }
}
