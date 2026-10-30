// Subtitle picker: only the .srt files of a folder the user chose once
// (Download/srt…), newest first. Android's own file window can't hide other
// files, so the app lists the folder itself.

import 'package:flutter/material.dart';

import '../platform.dart';
import '../theme.dart';

const _folderKey = 'subtitle_folder';

/// Opens the subtitle list and returns the chosen file, copied into the app.
Future<Picked?> pickSubtitle(BuildContext context) => Navigator.of(context).push<Picked>(MaterialPageRoute(builder: (_) => const SubtitlePage()));

class SubtitlePage extends StatefulWidget {
  const SubtitlePage({super.key});

  @override
  State<SubtitlePage> createState() => _SubtitlePageState();
}

class _SubtitlePageState extends State<SubtitlePage> {
  String? _tree;
  String _folderName = '';
  List<SubtitleFile>? _files;
  String _query = '';
  bool _loading = true;
  bool _importing = false;

  @override
  void initState() {
    super.initState();
    _load();
  }

  Future<void> _load() async {
    setState(() => _loading = true);
    final tree = (await Native.settings())[_folderKey] as String?;
    if (tree == null) {
      setState(() {
        _tree = null;
        _loading = false;
      });
      return;
    }
    try {
      final (name, files) = await Native.subtitles(tree);
      if (!mounted) return;
      setState(() {
        _tree = tree;
        _folderName = name;
        _files = files;
        _loading = false;
      });
    } catch (_) {
      // Access to the folder was lost (moved, deleted, permission revoked): choose again.
      await Native.saveSetting(_folderKey, null);
      if (!mounted) return;
      setState(() {
        _tree = null;
        _loading = false;
      });
    }
  }

  Future<void> _chooseFolder() async {
    final tree = await Native.pickFolder();
    if (tree == null) return;
    await Native.saveSetting(_folderKey, tree);
    _load();
  }

  Future<void> _use(SubtitleFile f) async {
    setState(() => _importing = true);
    try {
      final picked = await Native.importFile(f.uri);
      if (mounted) Navigator.pop(context, picked);
    } catch (e) {
      if (mounted) {
        setState(() => _importing = false);
        toast(context, '파일을 읽지 못했습니다: $e');
      }
    }
  }

  Future<void> _anyFile() async {
    final f = await Native.pickFile('any');
    if (f != null && mounted) Navigator.pop(context, f);
  }

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(
        title: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            const Text('자막(SRT) 선택'),
            if (_tree != null) Text('📁 $_folderName', style: const TextStyle(fontSize: 12, color: Colors.white54)),
          ],
        ),
        actions: [if (_tree != null) TextButton(onPressed: _chooseFolder, child: const Text('폴더 바꾸기'))],
      ),
      body: Stack(
        children: [
          _body(),
          if (_importing)
            const Positioned.fill(
              child: ColoredBox(
                color: Colors.black54,
                child: Center(child: CircularProgressIndicator()),
              ),
            ),
        ],
      ),
      bottomNavigationBar: SafeArea(
        child: TextButton(
          onPressed: _anyFile,
          child: const Text('목록에 없으면: 다른 위치의 파일 열기', style: TextStyle(fontSize: 12)),
        ),
      ),
    );
  }

  Widget _body() {
    if (_loading) return const Center(child: CircularProgressIndicator());
    if (_tree == null) {
      return Center(
        child: Padding(
          padding: const EdgeInsets.all(28),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              const Icon(Icons.subtitles_outlined, size: 48, color: Colors.white54),
              const SizedBox(height: 14),
              const Text(
                'SRT 파일이 있는 폴더를 한 번만 골라 주세요.\n(예: Download 또는 Download/srt)\n다음부터는 그 폴더의 SRT 파일만 바로 보입니다.',
                textAlign: TextAlign.center,
                style: TextStyle(height: 1.6),
              ),
              const SizedBox(height: 18),
              FilledButton.icon(onPressed: _chooseFolder, icon: const Icon(Icons.folder_open), label: const Text('자막 폴더 고르기')),
            ],
          ),
        ),
      );
    }
    final q = _query.trim().toLowerCase();
    final all = _files ?? const <SubtitleFile>[];
    final files = q.isEmpty ? all : all.where((f) => f.name.toLowerCase().contains(q)).toList();
    return Column(
      children: [
        if (all.length > 8)
          Padding(
            padding: const EdgeInsets.fromLTRB(16, 4, 16, 8),
            child: TextField(
              onChanged: (v) => setState(() => _query = v),
              decoration: InputDecoration(
                hintText: '파일 이름 검색',
                prefixIcon: const Icon(Icons.search),
                filled: true,
                fillColor: panel,
                isDense: true,
                border: OutlineInputBorder(borderRadius: BorderRadius.circular(24), borderSide: BorderSide.none),
              ),
            ),
          ),
        Expanded(
          child: files.isEmpty
              ? Center(
                  child: Text(
                    all.isEmpty ? '이 폴더에 SRT 파일이 없습니다.\n위의 [폴더 바꾸기]로 다른 폴더를 고르세요.' : '찾는 파일이 없습니다',
                    textAlign: TextAlign.center,
                    style: const TextStyle(color: Colors.white54, height: 1.6),
                  ),
                )
              : RefreshIndicator(
                  onRefresh: _load,
                  child: ListView.builder(
                    itemCount: files.length,
                    itemBuilder: (context, i) {
                      final f = files[i];
                      final when = DateTime.fromMillisecondsSinceEpoch(f.modified);
                      return ListTile(
                        leading: const CircleAvatar(
                          backgroundColor: Color(0xFF8A5A14),
                          child: Icon(Icons.subtitles, color: Colors.white),
                        ),
                        title: Text(f.name, maxLines: 1, overflow: TextOverflow.ellipsis),
                        subtitle: Text(
                          [if (f.folder.isNotEmpty) f.folder, if (f.modified > 0) '${when.month}월 ${when.day}일'].join(' · '),
                          style: const TextStyle(color: Colors.white54, fontSize: 12),
                        ),
                        onTap: () => _use(f),
                      );
                    },
                  ),
                ),
        ),
      ],
    );
  }
}
