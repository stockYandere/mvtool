// Choosing the font for lyrics and text: each name is shown in its own font.

import 'package:flutter/material.dart';

import '../fonts.dart';
import '../model.dart';
import '../platform.dart';
import '../theme.dart';
import 'controller.dart';

Future<void> showFontSheet(BuildContext context, EditorController c) => showModalBottomSheet<void>(
  context: context,
  isScrollControlled: true,
  builder: (_) => _FontSheet(c: c),
);

class _FontSheet extends StatefulWidget {
  const _FontSheet({required this.c});
  final EditorController c;

  @override
  State<_FontSheet> createState() => _FontSheetState();
}

class _FontSheetState extends State<_FontSheet> {
  List<FontChoice>? _fonts;
  bool _scanning = false;

  EditorController get c => widget.c;

  String? get _current => c.project.subtitle['font'] as String?;

  @override
  void initState() {
    super.initState();
    _load();
  }

  Future<void> _load() async {
    final fonts = await Fonts.local(c.engine);
    if (!mounted) return;
    setState(() {
      _fonts = fonts;
      _scanning = true;
    });
    _previews(fonts);
    final system = await Fonts.system(c.engine);
    if (!mounted) return;
    setState(() {
      _fonts = [...fonts, ...system];
      _scanning = false;
    });
    _previews(system);
  }

  Future<void> _previews(List<FontChoice> fonts) async {
    for (final f in fonts) {
      if (await Fonts.preview(f) != null && mounted) setState(() {});
    }
  }

  Future<void> _choose(FontChoice f) async {
    final style = copyJson(c.project.subtitle)..['font'] = f.path;
    await c.tryRun('set_subtitle', {'style': style}, (e) => toast(context, e));
    if (mounted) setState(() {});
  }

  Future<void> _add() async {
    final picked = await Native.pickFile('any');
    if (picked == null) return;
    final name = await Fonts.add(c.engine, picked);
    if (!mounted) return;
    if (name == null) {
      toast(context, '한글이 들어 있는 글꼴 파일(.ttf, .otf)이 아닙니다');
      return;
    }
    toast(context, '"$name" 글꼴을 추가했습니다');
    _load();
  }

  Future<void> _remove(FontChoice f) async {
    final ok = await confirm(context, '"${f.name}" 글꼴을 목록에서 뺄까요?', '빼기');
    if (!ok) return;
    if (_current == f.path) await _choose(_fonts!.first);
    await Fonts.remove(f);
    _load();
  }

  @override
  Widget build(BuildContext context) {
    final fonts = _fonts;
    final sample = c.project.lyrics.isNotEmpty ? c.project.lyrics.first['text'] as String : '가사가 이렇게 보여요';
    return SafeArea(
      child: SizedBox(
        height: MediaQuery.sizeOf(context).height * 0.7,
        child: Column(
          children: [
            const Padding(
              padding: EdgeInsets.fromLTRB(20, 0, 20, 4),
              child: Align(
                alignment: Alignment.centerLeft,
                child: Text('글씨체 · 가사 자막과 글자', style: TextStyle(fontSize: 17, fontWeight: FontWeight.w600)),
              ),
            ),
            Expanded(
              child: fonts == null
                  ? const Center(child: CircularProgressIndicator())
                  : ListView.builder(
                      itemCount: fonts.length + (_scanning ? 1 : 0),
                      itemBuilder: (context, i) {
                        if (i == fonts.length) {
                          return const ListTile(
                            leading: SizedBox(width: 22, height: 22, child: CircularProgressIndicator(strokeWidth: 2)),
                            title: Text('휴대폰 글꼴을 찾는 중', style: TextStyle(color: Colors.white54, fontSize: 13)),
                          );
                        }
                        final f = fonts[i];
                        final on = f.path == _current;
                        return ListTile(
                          selected: on,
                          leading: Icon(on ? Icons.radio_button_checked : Icons.radio_button_off, color: on ? accent : Colors.white38),
                          title: Text(
                            sample,
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: TextStyle(fontFamily: f.family, fontSize: 20, color: Colors.white),
                          ),
                          subtitle: Text('${f.name} · ${f.note}', style: const TextStyle(fontSize: 12, color: Colors.white54)),
                          trailing: f.userAdded ? IconButton(icon: const Icon(Icons.close, size: 18), onPressed: () => _remove(f)) : null,
                          onTap: () => _choose(f),
                        );
                      },
                    ),
            ),
            Padding(
              padding: const EdgeInsets.fromLTRB(16, 4, 16, 8),
              child: Row(
                children: [
                  TextButton.icon(onPressed: _add, icon: const Icon(Icons.add), label: const Text('글꼴 파일 추가')),
                  const Spacer(),
                  FilledButton(onPressed: () => Navigator.pop(context), child: const Text('완료')),
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }
}
