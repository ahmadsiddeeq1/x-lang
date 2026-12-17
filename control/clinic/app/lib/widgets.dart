import 'package:cached_network_image/cached_network_image.dart';
import 'package:flutter/material.dart';

import 'models.dart';

String? requiredField(String? value) => (value == null || value.trim().isEmpty) ? 'Required' : null;

class DoctorAvatar extends StatelessWidget {
  const DoctorAvatar({super.key, this.url, this.radius = 24});

  final String? url;
  final double radius;

  @override
  Widget build(BuildContext context) => CircleAvatar(
        radius: radius,
        backgroundImage: url == null ? null : CachedNetworkImageProvider(url!),
        child: url == null ? Icon(Icons.person, size: radius) : null,
      );
}

class StatusTag extends StatelessWidget {
  const StatusTag({super.key, required this.status, required this.label});

  static const _colors = {
    'booked': Colors.blue,
    'completed': Colors.green,
    'cancelled': Colors.grey,
    'no_show': Colors.red,
  };

  final String status;
  final String label;

  @override
  Widget build(BuildContext context) {
    final color = _colors[status] ?? Colors.grey;
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 4),
      decoration: BoxDecoration(color: color.withValues(alpha: 0.12), borderRadius: BorderRadius.circular(12)),
      child: Text(label, style: TextStyle(color: color.shade700, fontWeight: FontWeight.w600, fontSize: 12)),
    );
  }
}

class ErrorRetry extends StatelessWidget {
  const ErrorRetry({super.key, required this.message, required this.onRetry});

  final String message;
  final VoidCallback onRetry;

  @override
  Widget build(BuildContext context) => Padding(
        padding: const EdgeInsets.all(24),
        child: Column(mainAxisSize: MainAxisSize.min, children: [
          Text(message, textAlign: TextAlign.center),
          const SizedBox(height: 8),
          TextButton(onPressed: onRetry, child: const Text('Try again')),
        ]),
      );
}

class PagedList<T> extends StatefulWidget {
  const PagedList({super.key, required this.fetch, required this.itemBuilder, required this.emptyText});

  final Future<Paged<T>> Function(int page) fetch;
  final Widget Function(BuildContext context, T item) itemBuilder;
  final String emptyText;

  @override
  State<PagedList<T>> createState() => _PagedListState<T>();
}

class _PagedListState<T> extends State<PagedList<T>> {
  final _items = <T>[];
  var _page = 0;
  var _lastPage = 1;
  var _loading = false;
  var _generation = 0;
  Object? _error;

  bool get _hasMore => _page < _lastPage;

  @override
  void initState() {
    super.initState();
    _load(reset: true);
  }

  Future<void> _load({bool reset = false}) async {
    if (!reset && (_loading || !_hasMore)) return;
    final generation = ++_generation;
    setState(() {
      _loading = true;
      _error = null;
    });
    try {
      final result = await widget.fetch(reset ? 1 : _page + 1);
      if (!mounted || generation != _generation) return;
      setState(() {
        if (reset) _items.clear();
        _items.addAll(result.items);
        _page = result.currentPage;
        _lastPage = result.lastPage;
        _loading = false;
      });
    } catch (error) {
      if (!mounted || generation != _generation) return;
      setState(() {
        _error = error;
        _loading = false;
      });
    }
  }

  @override
  Widget build(BuildContext context) => RefreshIndicator(
        onRefresh: () => _load(reset: true),
        child: NotificationListener<ScrollNotification>(
          onNotification: (notification) {
            if (notification.metrics.extentAfter < 300 && _error == null) _load();
            return false;
          },
          child: _items.isEmpty
              ? ListView(physics: const AlwaysScrollableScrollPhysics(), children: [
                  SizedBox(height: 320, child: Center(child: _placeholder(context))),
                ])
              : ListView.builder(
                  physics: const AlwaysScrollableScrollPhysics(),
                  padding: const EdgeInsets.only(bottom: 16),
                  itemCount: _items.length + (_hasMore || _error != null ? 1 : 0),
                  itemBuilder: (context, index) => index < _items.length
                      ? widget.itemBuilder(context, _items[index])
                      : Center(
                          child: _error != null
                              ? ErrorRetry(message: '$_error', onRetry: _load)
                              : const Padding(padding: EdgeInsets.all(16), child: CircularProgressIndicator()),
                        ),
                ),
        ),
      );

  Widget _placeholder(BuildContext context) {
    if (_loading) return const CircularProgressIndicator();
    if (_error != null) return ErrorRetry(message: '$_error', onRetry: () => _load(reset: true));
    return Text(widget.emptyText, style: Theme.of(context).textTheme.bodyLarge);
  }
}
