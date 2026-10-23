// The app's own music list: every song on the phone, newest first, with search
// and a tap-to-listen preview.

import 'package:flutter/material.dart';

import '../model.dart';
import '../platform.dart';
import '../theme.dart';

/// Opens the music list and returns the chosen song, already copied into the app.
Future<Picked?> pickMusic(BuildContext context) => Navigator.of(context).push<Picked>(MaterialPageRoute(builder: (_) => const MusicPage()));

class MusicPage extends StatefulWidget {
  const MusicPage({super.key});

  @override
  State<MusicPage> createState() => _MusicPageState();
}

class _MusicPageState extends State<MusicPage> {
  String? _access;
  List<Song> _songs = [];
  String _query = '';
  String? _playing;
  bool _importing = false;

  @override
  void initState() {
    super.initState();
    _load();
  }

  @override
  void dispose() {
    Native.previewStop();
    super.dispose();
  }

  Future<void> _load() async {
    final access = await Native.mediaAccess('audio');
    final songs = access == 'denied' ? <Song>[] : await Native.music();
    if (!mounted) return;
    setState(() {
      _access = access;
      _songs = songs;
    });
  }

  Future<void> _listen(Song s) async {
    if (_playing == s.uri) {
      await Native.previewStop();
      setState(() => _playing = null);
      return;
    }
    setState(() => _playing = s.uri);
    try {
      // Start a little in, where songs usually get going.
      await Native.previewPlay(s.uri, s.durationMs > 60000 ? 30000 : 0);
    } catch (_) {
      if (mounted) {
        setState(() => _playing = null);
        toast(context, '이 파일은 재생할 수 없습니다');
      }
    }
  }

  Future<void> _use(Song s) async {
    await Native.previewStop();
    setState(() {
      _playing = null;
      _importing = true;
    });
    try {
      final picked = await Native.importFile(s.uri);
      if (mounted) Navigator.pop(context, picked);
    } catch (e) {
      if (mounted) {
        setState(() => _importing = false);
        toast(context, '음악을 가져오지 못했습니다: $e');
      }
    }
  }

  Future<void> _otherApp() async {
    await Native.previewStop();
    final f = await Native.pickFile('audio');
    if (f != null && mounted) Navigator.pop(context, f);
  }

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(
        title: const Text('음악 선택'),
        actions: [TextButton.icon(onPressed: _otherApp, icon: const Icon(Icons.folder_open, size: 18), label: const Text('파일에서'))],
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
              const Icon(Icons.library_music_outlined, size: 48, color: Colors.white54),
              const SizedBox(height: 14),
              const Text('휴대폰의 음악을 보여 주려면 음악 접근 권한이 필요합니다.', textAlign: TextAlign.center),
              const SizedBox(height: 18),
              FilledButton(
                onPressed: () async {
                  final a = await Native.mediaAccess('audio');
                  if (a == 'denied') await Native.openSettings();
                  _load();
                },
                child: const Text('권한 허용'),
              ),
              TextButton(onPressed: _otherApp, child: const Text('파일에서 찾기')),
            ],
          ),
        ),
      );
    }
    final q = _query.trim().toLowerCase();
    final songs = q.isEmpty ? _songs : _songs.where((s) => '${s.title} ${s.artist} ${s.name}'.toLowerCase().contains(q)).toList();
    return Column(
      children: [
        Padding(
          padding: const EdgeInsets.fromLTRB(16, 4, 16, 8),
          child: TextField(
            onChanged: (v) => setState(() => _query = v),
            decoration: InputDecoration(
              hintText: '노래 제목·가수 검색',
              prefixIcon: const Icon(Icons.search),
              filled: true,
              fillColor: panel,
              isDense: true,
              border: OutlineInputBorder(borderRadius: BorderRadius.circular(24), borderSide: BorderSide.none),
            ),
          ),
        ),
        Expanded(
          child: songs.isEmpty
              ? Center(
                  child: Text(_songs.isEmpty ? '휴대폰에 음악 파일이 없습니다' : '찾는 노래가 없습니다', style: const TextStyle(color: Colors.white54)),
                )
              : ListView.builder(
                  itemCount: songs.length,
                  itemBuilder: (context, i) {
                    final s = songs[i];
                    final playing = _playing == s.uri;
                    final when = DateTime.fromMillisecondsSinceEpoch(s.added * 1000);
                    return ListTile(
                      onTap: () => _listen(s),
                      leading: CircleAvatar(
                        backgroundColor: playing ? accent : const Color(0xFF5C6BC0),
                        child: Icon(playing ? Icons.stop : Icons.music_note, color: Colors.white),
                      ),
                      title: Text(s.title, maxLines: 1, overflow: TextOverflow.ellipsis),
                      subtitle: Text(
                        [if (s.artist.isNotEmpty) s.artist, formatTime(s.durationMs), '${when.month}월 ${when.day}일'].join(' · '),
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: const TextStyle(color: Colors.white54, fontSize: 12),
                      ),
                      trailing: FilledButton.tonal(onPressed: () => _use(s), child: const Text('사용')),
                    );
                  },
                ),
        ),
      ],
    );
  }
}
