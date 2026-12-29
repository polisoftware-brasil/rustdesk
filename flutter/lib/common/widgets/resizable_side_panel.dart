import 'dart:math';

import 'package:flutter/material.dart';
import 'package:flutter_hbb/models/platform_model.dart';

const double _kDividerWidth = 12;
const double _kMinContentWidth = 120;
// One 220 px peer card (see peers_view.dart) plus the 12 px spacing.
const double _kPeerCardWidth = 232;

/// A [Row] that lets a [ResizableSidePanel] inside it cap its width to the space the row actually has.
class ResizablePanelRow extends StatelessWidget {
  final List<Widget> children;

  const ResizablePanelRow({Key? key, required this.children})
      : super(key: key);

  @override
  Widget build(BuildContext context) => LayoutBuilder(
      builder: (context, constraints) => _AvailableWidth(
          width: constraints.maxWidth, child: Row(children: children)));
}

class _AvailableWidth extends InheritedWidget {
  final double width;

  const _AvailableWidth({required this.width, required Widget child})
      : super(child: child);

  @override
  bool updateShouldNotify(_AvailableWidth oldWidget) =>
      width != oldWidget.width;
}

class ResizableSidePanel extends StatefulWidget {
  static const double minWidth = 150;
  static const double maxWidth = 300;

  final String optionKey;
  final double defaultWidth;
  final Widget child;

  const ResizableSidePanel({
    Key? key,
    required this.optionKey,
    required this.defaultWidth,
    required this.child,
  }) : super(key: key);

  @override
  State<ResizableSidePanel> createState() => _ResizableSidePanelState();
}

class _ResizableSidePanelState extends State<ResizableSidePanel> {
  late double _width;
  double _cap = double.infinity;
  // Patch Polisoftware: o painel pode crescer ate metade da largura disponivel
  // (o upstream limita a maxWidth = 300). _maxW so e conhecido no build, entao
  // o initState nao reduz uma largura salva maior que maxWidth.
  double _maxW = ResizableSidePanel.maxWidth;

  @override
  void initState() {
    super.initState();
    final saved =
        double.tryParse(bind.mainGetLocalOption(key: widget.optionKey));
    _width = max(saved ?? widget.defaultWidth, ResizableSidePanel.minWidth);
  }

  double _clamp(double w) =>
      w.clamp(ResizableSidePanel.minWidth, _maxW).toDouble();

  void _persist() => bind.mainSetLocalOption(
      key: widget.optionKey, value: _width.toStringAsFixed(0));

  @override
  Widget build(BuildContext context) {
    final available = context
        .dependOnInheritedWidgetOfExactType<_AvailableWidth>()
        ?.width;
    final room = (available ?? double.infinity) - _kDividerWidth;
    _cap = room.isFinite
        ? max(
            0.0,
            max(room - _kPeerCardWidth,
                min(ResizableSidePanel.minWidth, room - _kMinContentWidth)))
        : double.infinity;
    _maxW = room.isFinite
        ? max(ResizableSidePanel.maxWidth, room / 2)
        : ResizableSidePanel.maxWidth;
    final shown = min(min(_width, _cap), _maxW);
    final sign = Directionality.of(context) == TextDirection.rtl ? -1.0 : 1.0;
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        SizedBox(width: shown, child: widget.child),
        MouseRegion(
          cursor: SystemMouseCursors.resizeLeftRight,
          child: GestureDetector(
            behavior: HitTestBehavior.translucent,
            // Le os campos no momento do evento: mais de um drag update pode
            // chegar entre frames, e um valor capturado no build perderia os
            // deltas anteriores (barra mais lenta que o ponteiro).
            onHorizontalDragUpdate: (details) => setState(() => _width = _clamp(
                min(min(_width, _cap), _maxW) + sign * details.delta.dx)),
            onHorizontalDragEnd: (_) => _persist(),
            onHorizontalDragCancel: _persist,
            child:
                const SizedBox(width: _kDividerWidth, height: double.infinity),
          ),
        ),
      ],
    );
  }
}

extension ResizableSidePanelExt on Widget {
  Widget resizable(String optionKey, {required double defaultWidth}) =>
      ResizableSidePanel(
          optionKey: optionKey, defaultWidth: defaultWidth, child: this);
}
