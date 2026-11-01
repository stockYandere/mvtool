// The editor: preview on top, play bar, timeline, and a tool bar that changes
// with the selection (like CapCut).

import 'package:flutter/material.dart';

import '../model.dart';
import '../platform.dart';
import '../theme.dart';
import 'controller.dart';
import 'export_sheet.dart';
import 'photo_tray.dart';
import 'preview.dart';
import 'timeline.dart';
import 'tools.dart';

class EditorPage extends StatefulWidget {
  const EditorPage({super.key, required this.controller});
  final EditorController controller;

  @override
  State<EditorPage> createState() => _EditorPageState();
}

class _EditorPageState extends State<EditorPage> with TickerProviderStateMixin {
  EditorController get c => widget.controller;
  late final Tools tools = Tools(c, () => context);

  @override
  void initState() {
    super.initState();
    c.addListener(_changed);
  }

  @override
  void dispose() {
    c.removeListener(_changed);
    super.dispose();
  }

  void _changed() => setState(() {});

  Future<void> _leave() async {
    c.pause();
    await c.save();
  }

  Future<void> _rename() async {
    final name = await askText(context, '프로젝트 이름', c.name);
    if (name != null && name.trim().isNotEmpty) c.rename(name.trim());
  }

  @override
  Widget build(BuildContext context) {
    return PopScope(
      onPopInvokedWithResult: (didPop, _) {
        if (didPop) _leave();
      },
      child: Scaffold(
        appBar: AppBar(
          titleSpacing: 0,
          title: GestureDetector(
            onTap: _rename,
            child: Text(c.name, style: const TextStyle(fontSize: 16)),
          ),
          actions: [
            IconButton(tooltip: '실행 취소', onPressed: c.canUndo ? c.undo : null, icon: const Icon(Icons.undo)),
            IconButton(tooltip: '다시 실행', onPressed: c.canRedo ? c.redo : null, icon: const Icon(Icons.redo)),
            Padding(
              padding: const EdgeInsets.only(right: 10, left: 4),
              child: FilledButton(
                onPressed: c.project.scenes.isEmpty
                    ? null
                    : () {
                        c.pause();
                        showExportSheet(context, c);
                      },
                style: FilledButton.styleFrom(padding: const EdgeInsets.symmetric(horizontal: 16), visualDensity: VisualDensity.compact),
                child: const Text('내보내기'),
              ),
            ),
          ],
        ),
        body: Stack(
          children: [
            Column(
              children: [
                Expanded(
                  flex: 11,
                  child: Padding(
                    padding: const EdgeInsets.symmetric(horizontal: 8),
                    child: Preview(c: c, onFillCell: tools.fillCells, onAddPhotos: tools.addPhotos, onAddMusic: tools.addMusic),
                  ),
                ),
                if (c.trayVisible) PhotoTray(c: c, onAdd: tools.addToTray),
                _PlayBar(c: c, vsync: this),
                Expanded(
                  flex: 8,
                  child: Timeline(c: c, onAddPhotos: tools.addPhotos, onFillGap: tools.fillGap),
                ),
                // What can be done right now, in one line (like MV Pocket).
                Container(
                  width: double.infinity,
                  color: panel,
                  padding: const EdgeInsets.fromLTRB(14, 6, 14, 0),
                  child: Text(
                    c.hint,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: const TextStyle(fontSize: 12, color: Colors.white60),
                  ),
                ),
                ToolBar(tools: tools),
              ],
            ),
            if (c.busy != null)
              Positioned.fill(
                child: ColoredBox(
                  color: Colors.black54,
                  child: Center(
                    child: Card(
                      child: Padding(
                        padding: const EdgeInsets.all(24),
                        child: Column(
                          mainAxisSize: MainAxisSize.min,
                          children: [
                            const CircularProgressIndicator(),
                            const SizedBox(height: 16),
                            StreamBuilder<(int, int)>(
                              stream: Native.importProgress,
                              builder: (context, snap) => Text(snap.hasData ? '${c.busy} ${snap.data!.$1}/${snap.data!.$2}' : c.busy!),
                            ),
                          ],
                        ),
                      ),
                    ),
                  ),
                ),
              ),
          ],
        ),
      ),
    );
  }
}

class _PlayBar extends StatelessWidget {
  const _PlayBar({required this.c, required this.vsync});
  final EditorController c;
  final TickerProvider vsync;

  @override
  Widget build(BuildContext context) {
    return SizedBox(
      height: 44,
      child: Row(
        children: [
          const SizedBox(width: 16),
          ValueListenableBuilder<int>(
            valueListenable: c.playhead,
            builder: (context, t, _) => Text.rich(
              TextSpan(
                children: [
                  TextSpan(
                    text: formatTime(t, tenths: true),
                    style: const TextStyle(color: Colors.white),
                  ),
                  TextSpan(
                    text: ' / ${formatTime(c.total)}',
                    style: const TextStyle(color: Colors.white54),
                  ),
                ],
              ),
              style: const TextStyle(fontSize: 13, fontFeatures: [FontFeature.tabularFigures()]),
            ),
          ),
          const Spacer(),
          IconButton(iconSize: 34, onPressed: () => c.togglePlay(vsync), icon: Icon(c.playing ? Icons.pause_circle_filled : Icons.play_circle_fill)),
          const Spacer(),
          IconButton(
            tooltip: c.trayVisible ? '사진 줄 숨기기' : '사진 줄 보이기',
            onPressed: c.toggleTray,
            isSelected: c.trayVisible,
            icon: Badge(isLabelVisible: !c.trayVisible && c.tray.isNotEmpty, label: Text('${c.tray.length}'), child: const Icon(Icons.photo_library_outlined)),
            selectedIcon: const Icon(Icons.photo_library),
          ),
          IconButton(tooltip: '전체 보기', onPressed: () => c.fitTimeline?.call(), icon: const Icon(Icons.fit_screen_outlined)),
          IconButton(tooltip: '처음으로', onPressed: () => c.seek(0), icon: const Icon(Icons.skip_previous)),
          IconButton(tooltip: '끝으로', onPressed: () => c.seek(c.total), icon: const Icon(Icons.skip_next)),
          const SizedBox(width: 6),
        ],
      ),
    );
  }
}
