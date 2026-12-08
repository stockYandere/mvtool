// Export: pick size, frame rate and quality; the phone's encoder makes the MP4,
// which lands in the gallery (Movies/MV Tool).

import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../model.dart';
import '../platform.dart';
import 'controller.dart';

/// Even output sizes whose shorter side is [short] px, keeping the project's shape.
(int, int) outputSize(Json p, int short) {
  final k = short / (p.width < p.height ? p.width : p.height);
  int even(double v) => ((v / 2).round() * 2);
  return (even(p.width * k), even(p.height * k));
}

Future<void> showExportSheet(BuildContext context, EditorController c) {
  return showModalBottomSheet<void>(
    context: context,
    isScrollControlled: true,
    isDismissible: false,
    builder: (_) => _ExportSheet(c: c),
  );
}

class _ExportSheet extends StatefulWidget {
  const _ExportSheet({required this.c});
  final EditorController c;

  @override
  State<_ExportSheet> createState() => _ExportSheetState();
}

class _ExportSheetState extends State<_ExportSheet> {
  int _short = 1080;
  int _fps = 30;
  bool _high = false;
  double? _progress;
  String? _result;
  String? _error;
  StreamSubscription<double>? _sub;
  final _clock = Stopwatch();

  EditorController get c => widget.c;

  @override
  void dispose() {
    _sub?.cancel();
    super.dispose();
  }

  int get _bitrate {
    final (w, h) = outputSize(c.project, _short);
    // ~0.12 bits per pixel per frame at 30 fps, more for "high".
    final bits = w * h * _fps * (_high ? 0.18 : 0.11);
    return bits.round().clamp(2000000, 40000000);
  }

  Future<void> _start() async {
    await c.save();
    final (w, h) = outputSize(c.project, _short);
    setState(() {
      _progress = 0;
      _error = null;
    });
    _clock
      ..reset()
      ..start();
    _sub = Native.exportProgress.listen((p) {
      if (mounted) setState(() => _progress = p);
    });
    try {
      final uri = await Native.export(engine: c.engine.address, width: w, height: h, fps: _fps, bitrate: _bitrate);
      if (!mounted) return;
      setState(() {
        _result = uri;
        _progress = null;
        if (uri == null) _error = '취소했습니다';
      });
    } on PlatformException catch (e) {
      if (!mounted) return;
      setState(() {
        _error = e.message ?? e.code;
        _progress = null;
      });
    } finally {
      _clock.stop();
      _sub?.cancel();
    }
  }

  String _phase() {
    final p = _progress ?? 0;
    if (p < 0.01) return '음악 불러오는 중';
    if (p < 0.10) return '음악 인코딩 중';
    if (p < 0.98) return '영상 만드는 중';
    return '갤러리에 저장 중';
  }

  String _eta() {
    final p = _progress ?? 0;
    if (p < 0.13 || p >= 0.98) return '';
    final left = _clock.elapsedMilliseconds * (1 - p) / p;
    return ' · 약 ${(left / 1000).ceil()}초 남음';
  }

  @override
  Widget build(BuildContext context) {
    final total = c.project.totalMs;
    final (w, h) = outputSize(c.project, _short);
    final working = _progress != null;
    return PopScope(
      // Leaving mid-export would orphan it; cancel first.
      canPop: !working,
      child: SafeArea(
        child: Padding(
          padding: const EdgeInsets.fromLTRB(20, 0, 20, 20),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              const Text('내보내기', style: TextStyle(fontSize: 18, fontWeight: FontWeight.w700)),
              const SizedBox(height: 4),
              Text(
                '${formatTime(total)} · $w×$h · ${_fps}fps · 약 ${(_bitrate / 8 * total / 1000 / 1e6 + 0.5).round()}MB',
                style: const TextStyle(color: Colors.white60),
              ),
              const SizedBox(height: 16),
              if (_result != null) ...[
                const Row(
                  children: [
                    Icon(Icons.check_circle, color: Colors.greenAccent),
                    SizedBox(width: 8),
                    Text('갤러리의 Movies/MV Tool에 저장했습니다'),
                  ],
                ),
                const SizedBox(height: 16),
                Row(
                  children: [
                    Expanded(
                      child: OutlinedButton.icon(onPressed: () => Native.openVideo(_result!), icon: const Icon(Icons.play_arrow), label: const Text('보기')),
                    ),
                    const SizedBox(width: 10),
                    Expanded(
                      child: FilledButton.icon(onPressed: () => Native.shareVideo(_result!), icon: const Icon(Icons.share), label: const Text('공유')),
                    ),
                  ],
                ),
                const SizedBox(height: 8),
                Center(
                  child: TextButton(onPressed: () => Navigator.pop(context), child: const Text('닫기')),
                ),
              ] else if (working) ...[
                LinearProgressIndicator(value: _progress),
                const SizedBox(height: 10),
                Text('${((_progress ?? 0) * 100).floor()}% · ${_phase()}${_eta()}'),
                const SizedBox(height: 4),
                const Text('홈으로 나가거나 화면을 꺼도 계속됩니다 · 알림에서 확인', style: TextStyle(color: Colors.white54, fontSize: 12)),
                const SizedBox(height: 12),
                Center(
                  child: TextButton(onPressed: Native.cancelExport, child: const Text('취소')),
                ),
              ] else ...[
                const Text('해상도', style: TextStyle(color: Colors.white70)),
                const SizedBox(height: 6),
                Wrap(
                  spacing: 8,
                  children: [
                    for (final (label, s) in [('720p', 720), ('1080p', 1080), ('2K', 1440)])
                      ChoiceChip(label: Text(label), selected: _short == s, onSelected: (_) => setState(() => _short = s)),
                  ],
                ),
                const SizedBox(height: 12),
                const Text('프레임', style: TextStyle(color: Colors.white70)),
                const SizedBox(height: 6),
                Wrap(
                  spacing: 8,
                  children: [
                    for (final f in [24, 30, 60]) ChoiceChip(label: Text('${f}fps'), selected: _fps == f, onSelected: (_) => setState(() => _fps = f)),
                  ],
                ),
                const SizedBox(height: 12),
                SwitchListTile(
                  contentPadding: EdgeInsets.zero,
                  title: const Text('고화질'),
                  subtitle: const Text('파일이 커지지만 더 선명합니다'),
                  value: _high,
                  onChanged: (v) => setState(() => _high = v),
                ),
                if (_error != null)
                  Padding(
                    padding: const EdgeInsets.only(bottom: 8),
                    child: Text(_error!, style: const TextStyle(color: Colors.redAccent)),
                  ),
                Row(
                  children: [
                    TextButton(onPressed: () => Navigator.pop(context), child: const Text('닫기')),
                    const Spacer(),
                    FilledButton.icon(onPressed: _start, icon: const Icon(Icons.file_download_outlined), label: const Text('내보내기')),
                  ],
                ),
              ],
            ],
          ),
        ),
      ),
    );
  }
}
