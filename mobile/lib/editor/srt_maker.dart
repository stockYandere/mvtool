// Making subtitles while the song plays: paste the lyrics, press once when the
// first line starts, then [자르기] each time a line ends (the next one starts
// right there). [쉼] ends a line without starting the next, for instrumental
// breaks; the next press then starts it. [↶] takes back the last press.

import 'dart:math' as math;

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../model.dart';
import '../theme.dart';
import 'controller.dart';

class SrtMakerPage extends StatefulWidget {
  const SrtMakerPage({super.key, required this.c});
  final EditorController c;

  @override
  State<SrtMakerPage> createState() => _SrtMakerPageState();
}

/// One finished or running line: [end] is null while it is being sung.
class _Mark {
  _Mark(this.start);
  final int start;
  int? end;
}

class _SrtMakerPageState extends State<SrtMakerPage> with TickerProviderStateMixin {
  EditorController get c => widget.c;
  late final _text = TextEditingController(text: c.project.lyrics.map((l) => l['text']).join('\n'));
  List<String> _lines = [];
  final _marks = <_Mark>[];
  bool _running = false;

  @override
  void dispose() {
    c.pause();
    _text.dispose();
    super.dispose();
  }

  int get _now => c.playhead.value;

  /// Line being sung, or null between lines.
  _Mark? get _open => _marks.isNotEmpty && _marks.last.end == null ? _marks.last : null;

  /// Index of the line the next press is about.
  int get _index => _open != null ? _marks.length - 1 : _marks.length;

  bool get _finished => _open == null && _marks.length >= _lines.length;

  void _start() {
    _lines = _text.text.split('\n').map((l) => l.trim()).where((l) => l.isNotEmpty).toList();
    if (_lines.isEmpty) return;
    _marks.clear();
    c.pause();
    c.seek(c.project.audioRange()?.$1 ?? 0);
    c.play(this);
    setState(() => _running = true);
  }

  /// The big button: start the first line, cut (end this line, next starts), or
  /// start the next line after a break.
  void _main() {
    HapticFeedback.lightImpact();
    final t = _now;
    final open = _open;
    if (open == null) {
      if (_marks.length < _lines.length) _marks.add(_Mark(t));
    } else {
      open.end = math.max(t, open.start + 100);
      if (_marks.length < _lines.length) _marks.add(_Mark(open.end!));
    }
    _afterPress();
  }

  /// Ends the line being sung without starting the next (an instrumental break).
  void _rest() {
    final open = _open;
    if (open == null) return;
    HapticFeedback.lightImpact();
    open.end = math.max(_now, open.start + 100);
    _afterPress();
  }

  void _afterPress() {
    if (_finished) {
      c.pause();
    }
    setState(() {});
  }

  /// Takes back the last press and replays from a little before it.
  void _undo() {
    if (_marks.isEmpty) return;
    final last = _marks.last;
    int back;
    if (last.end == null) {
      // The running line came from a press: drop it, and reopen the previous
      // line if that press had cut it.
      _marks.removeLast();
      back = last.start;
      if (_marks.isNotEmpty && _marks.last.end == last.start) _marks.last.end = null;
    } else {
      back = last.end!;
      last.end = null;
    }
    c.seek(math.max(0, back - 3000));
    if (!c.playing) c.play(this);
    setState(() {});
  }

  Future<void> _save() async {
    c.pause();
    final open = _open;
    if (open != null) open.end = math.max(_now, open.start + 100);
    final lyrics = [
      for (var i = 0; i < _marks.length && i < _lines.length; i++)
        if (_marks[i].end != null) {'start_ms': _marks[i].start, 'end_ms': _marks[i].end, 'text': _lines[i]},
    ];
    if (lyrics.isEmpty) {
      setState(() => _running = false);
      return;
    }
    await c.tryRun('set_lyrics', {'lyrics': lyrics}, (e) => toast(context, e));
    final slots = await c.lyricSlots();
    if (!mounted) return;
    toast(context, slots > 0 ? '가사 ${lyrics.length}줄마다 빈 자리를 만들었습니다. [사진]으로 고르면 차례로 들어가요' : '가사 ${lyrics.length}줄의 시간을 맞췄습니다. 타임라인에서 양 끝을 끌어 다듬을 수 있어요');
    Navigator.pop(context);
  }

  @override
  Widget build(BuildContext context) => _running ? _timing() : _setup();

  Widget _setup() {
    return Scaffold(
      appBar: AppBar(title: const Text('SRT 만들기')),
      body: Padding(
        padding: const EdgeInsets.all(16),
        child: Column(
          children: [
            const Text(
              '가사를 한 줄에 한 줄씩 붙여 넣고 [시작]을 누르세요.\n'
              '노래가 나오면 첫 줄이 시작될 때 한 번 누르고, 그다음부터는 한 줄이 끝날 때마다 [자르기]를 누르면 됩니다. '
              '간주처럼 쉬는 부분에서는 [쉼]을 누르세요.',
              style: TextStyle(color: Colors.white70, height: 1.5),
            ),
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

  Widget _timing() {
    final i = _index;
    final open = _open;
    final String main;
    if (_finished) {
      main = '끝까지 맞췄어요';
    } else if (_marks.isEmpty) {
      main = '첫 줄 시작';
    } else if (open == null) {
      main = '다음 줄 시작';
    } else if (i == _lines.length - 1) {
      main = '마지막 줄 끝';
    } else {
      main = '자르기';
    }
    final hint = _finished
        ? '[저장]을 누르면 가사가 들어갑니다'
        : _marks.isEmpty
        ? '노래에서 첫 줄이 시작될 때 누르세요'
        : open == null
        ? '쉬는 중 · 다음 줄이 시작될 때 누르세요'
        : '이 줄이 끝날 때 누르세요';
    return Scaffold(
      appBar: AppBar(
        title: Text('${math.min(_marks.where((m) => m.end != null).length, _lines.length)} / ${_lines.length}줄'),
        actions: [TextButton(onPressed: _save, child: Text(_finished ? '저장' : '여기까지 저장'))],
      ),
      body: SafeArea(
        child: Column(
          children: [
            ValueListenableBuilder<int>(
              valueListenable: c.playhead,
              builder: (context, t, _) => Text(formatTime(t, tenths: true), style: const TextStyle(fontSize: 18)),
            ),
            const SizedBox(height: 20),
            if (i > 0 && i - 1 < _lines.length)
              Text(
                _lines[i - 1],
                style: const TextStyle(color: Colors.white38),
                textAlign: TextAlign.center,
              ),
            const SizedBox(height: 10),
            Padding(
              padding: const EdgeInsets.symmetric(horizontal: 20),
              child: Text(
                i < _lines.length ? _lines[i] : '',
                textAlign: TextAlign.center,
                style: TextStyle(fontSize: 24, fontWeight: FontWeight.w700, color: open != null ? accent : Colors.white),
              ),
            ),
            const SizedBox(height: 10),
            if (i + 1 < _lines.length)
              Text(
                _lines[i + 1],
                style: const TextStyle(color: Colors.white54),
                textAlign: TextAlign.center,
              ),
            const SizedBox(height: 16),
            Text(hint, style: const TextStyle(color: Colors.white54, fontSize: 13)),
            const Spacer(),
            Padding(
              padding: const EdgeInsets.fromLTRB(24, 0, 24, 12),
              child: Row(
                children: [
                  Expanded(
                    child: OutlinedButton.icon(onPressed: _marks.isEmpty ? null : _undo, icon: const Icon(Icons.undo), label: const Text('한 번 취소')),
                  ),
                  const SizedBox(width: 12),
                  Expanded(
                    child: OutlinedButton.icon(
                      onPressed: open == null ? null : _rest,
                      icon: const Icon(Icons.pause_circle_outline),
                      label: const Text('쉼 (여기서 끝)'),
                    ),
                  ),
                ],
              ),
            ),
            Padding(
              padding: const EdgeInsets.fromLTRB(24, 0, 24, 24),
              child: SizedBox(
                width: double.infinity,
                height: 150,
                child: FilledButton(
                  onPressed: _finished ? _save : _main,
                  style: FilledButton.styleFrom(shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(24))),
                  child: Text(main, style: const TextStyle(fontSize: 24)),
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }
}
