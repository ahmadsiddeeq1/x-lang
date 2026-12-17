import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

import '../../core/api/api_client.dart';
import '../../core/format.dart';
import '../../core/models.dart';
import '../../core/paged.dart';
import '../../core/session.dart';
import '../../core/theme.dart';
import '../../widgets/common.dart';
import '../../widgets/link_text.dart';
import '../../widgets/report_sheet.dart';
import '../extras/captions.dart';
import '../extras/extras.dart';

Future<void> showCommentSheet(BuildContext context, Video video, {ValueChanged<int>? onCount}) {
  return showModalBottomSheet(
    context: context,
    isScrollControlled: true,
    builder: (_) => CommentSheet(video: video, onCount: onCount),
  );
}

class CommentSheet extends ConsumerStatefulWidget {
  const CommentSheet({super.key, required this.video, this.onCount});

  final Video video;
  final ValueChanged<int>? onCount;

  @override
  ConsumerState<CommentSheet> createState() => _CommentSheetState();
}

class _CommentSheetState extends ConsumerState<CommentSheet> {
  static final _mentionAtCursor = RegExp(r'(?:^|\s)@([\w.]+)$');

  late final _paged = PagedController<Comment>(_fetch);
  final _input = TextEditingController();
  final _focus = FocusNode();
  final _replyCursors = <String, String?>{};
  final _loadingReplies = <String>{};
  late int _count = widget.video.comments;
  late bool _allowComments = widget.video.allowComments;
  String _sort = 'top';
  Comment? _replyTo;
  bool _sending = false;
  List<UserSummary> _suggestions = [];
  Timer? _debounce;

  Color get _muted => Theme.of(context).colorScheme.onSurfaceVariant;

  @override
  void initState() {
    super.initState();
    _paged.refresh();
  }

  @override
  void dispose() {
    _debounce?.cancel();
    _paged.dispose();
    _input.dispose();
    _focus.dispose();
    super.dispose();
  }

  Future<PageResult<Comment>> _fetch(String? cursor) async {
    final res = asJson(await ref
        .read(apiProvider)
        .get('/videos/${widget.video.id}/comments', query: {'sort': _sort, if (cursor != null) 'cursor': cursor}));
    if (cursor == null && mounted) {
      final meta = asJson(res['meta']);
      setState(() => _allowComments = meta['allow_comments'] != false);
      _setCount(meta['comments_count'] as int? ?? _count);
    }
    return PageResult(parseList(res['data'], Comment.fromJson), res['next_cursor'] as String?);
  }

  Future<void> _refresh() {
    _replyCursors.clear();
    return _paged.refresh();
  }

  void _setCount(int n) {
    final count = n < 0 ? 0 : n;
    if (count == _count) return;
    setState(() => _count = count);
    widget.onCount?.call(count);
  }

  Comment? _parentOf(Comment c) => _paged.items.where((p) => p.id == c.parentId).firstOrNull;

  Future<void> _loadReplies(Comment c) async {
    setState(() => _loadingReplies.add(c.id));
    try {
      final cursor = _replyCursors[c.id];
      final res = asJson(
          await ref.read(apiProvider).get('/comments/${c.id}/replies', query: {if (cursor != null) 'cursor': cursor}));
      final shown = {for (final r in c.replies) r.id};
      c.replies.addAll(parseList(res['data'], Comment.fromJson).where((r) => !shown.contains(r.id)));
      _replyCursors[c.id] = res['next_cursor'] as String?;
    } catch (e) {
      if (mounted) showError(context, e);
    }
    if (mounted) setState(() => _loadingReplies.remove(c.id));
  }

  Future<void> _thunder(Comment c) async {
    if (!requireLogin(context, ref)) return;
    HapticFeedback.lightImpact();
    final on = !c.thundered;
    void toggle(bool value) => setState(() {
          c.thundered = value;
          c.thunders += value ? 1 : -1;
        });
    toggle(on);
    try {
      final api = ref.read(apiProvider);
      final res = asJson(await (on ? api.put('/comments/${c.id}/thunder') : api.delete('/comments/${c.id}/thunder')));
      if (mounted) {
        setState(() => c.creatorLiked = res['creator_liked'] as bool? ?? (c.creatorLiked && !widget.video.isOwner));
      }
    } catch (_) {
      if (mounted) toggle(!on);
    }
  }

  void _reply(Comment c) {
    if (!requireLogin(context, ref)) return;
    setState(() => _replyTo = c);
    _focus.requestFocus();
  }

  Future<void> _send() async {
    final text = _input.text.trim();
    if (!requireLogin(context, ref) || text.isEmpty || _sending) return;
    final target = _replyTo;
    setState(() => _sending = true);
    try {
      final c = Comment.fromJson(asJson(await ref.read(apiProvider).post('/videos/${widget.video.id}/comments', data: {
        'body': text,
        if (target != null) ...{'parent_id': target.parentId ?? target.id, 'reply_to_user_id': target.author.id},
      })));
      if (!mounted) return;
      _input.clear();
      if (c.isHeld) showSnack(context, 'Your comment is only visible to you for now.');
      final parent = _parentOf(c);
      setState(() {
        _replyTo = null;
        _suggestions = [];
        parent?.replies.add(c);
        parent?.repliesCount++;
      });
      if (c.parentId == null) _paged.insertFirst(c);
      if (!c.isHeld) _setCount(_count + 1);
    } catch (e) {
      if (mounted) showError(context, e);
    } finally {
      if (mounted) setState(() => _sending = false);
    }
  }

  Future<void> _delete(Comment c) async {
    try {
      await ref.read(apiProvider).delete('/comments/${c.id}');
      if (!mounted) return;
      final parent = _parentOf(c);
      if (parent == null) {
        _paged.removeWhere((p) => p.id == c.id);
      } else {
        setState(() {
          parent.replies.remove(c);
          parent.repliesCount--;
        });
      }
      _setCount(_count - 1 - (parent == null ? c.repliesCount : 0));
    } catch (e) {
      if (mounted) showError(context, e);
    }
  }

  Future<void> _pin(Comment c) async {
    try {
      final api = ref.read(apiProvider);
      await (c.isPinned ? api.delete('/comments/${c.id}/pin') : api.put('/comments/${c.id}/pin'));
      await _refresh();
    } catch (e) {
      if (mounted) showError(context, e);
    }
  }

  String? _mentionQuery() {
    final selection = _input.selection;
    if (!selection.isValid || !selection.isCollapsed) return null;
    return _mentionAtCursor.firstMatch(_input.text.substring(0, selection.baseOffset))?.group(1);
  }

  void _onChanged(String _) {
    _debounce?.cancel();
    final q = _mentionQuery();
    if (q == null) {
      if (_suggestions.isNotEmpty) setState(() => _suggestions = []);
      return;
    }
    _debounce = Timer(const Duration(milliseconds: 250), () async {
      try {
        final res = asJson(await ref.read(apiProvider).get('/mentions/suggest', query: {'q': q}));
        if (mounted && _mentionQuery() == q) setState(() => _suggestions = parseList(res['data'], UserSummary.fromJson));
      } catch (_) {}
    });
  }

  void _pick(UserSummary u) {
    final q = _mentionQuery();
    if (q == null) return;
    final end = _input.selection.baseOffset;
    final start = end - q.length - 1;
    final mention = '@${u.username} ';
    _input.value = TextEditingValue(
      text: _input.text.replaceRange(start, end, mention),
      selection: TextSelection.collapsed(offset: start + mention.length),
    );
    setState(() => _suggestions = []);
  }

  void _menu(Comment c) {
    HapticFeedback.selectionClick();
    final videoReply = ref.read(sessionProvider).signedIn && extrasFeature(ref, 'video_replies');
    showModalBottomSheet<void>(
      context: context,
      builder: (sheet) {
        Widget item(IconData icon, String label, VoidCallback onTap, {Color? color}) => ListTile(
              leading: Icon(icon, color: color),
              title: Text(label, style: TextStyle(color: color)),
              onTap: () {
                Navigator.pop(sheet);
                onTap();
              },
            );
        return SafeArea(
          child: Column(mainAxisSize: MainAxisSize.min, children: [
            if (videoReply)
              item(Icons.videocam_outlined, 'Reply with a video',
                  () => context.push('/remix', extra: RemixArgs.reply(c, widget.video))),
            item(Icons.copy_rounded, 'Copy', () => Clipboard.setData(ClipboardData(text: c.body))),
            if (c.canPin) item(Icons.push_pin_outlined, c.isPinned ? 'Unpin' : 'Pin comment', () => _pin(c)),
            if (c.canDelete)
              item(Icons.delete_outline, 'Delete', () => _delete(c), color: Colors.red)
            else
              item(Icons.flag_outlined, 'Report', () => showReportSheet(context, ref, type: 'comment', id: c.id)),
          ]),
        );
      },
    );
  }

  @override
  Widget build(BuildContext context) {
    final signedIn = ref.watch(sessionProvider).signedIn;
    final canComment = _allowComments || widget.video.isOwner;
    return SizedBox(
      height: MediaQuery.sizeOf(context).height * .74,
      child: Padding(
        padding: EdgeInsets.only(bottom: MediaQuery.viewInsetsOf(context).bottom),
        child: Column(children: [
          Padding(
            padding: const EdgeInsets.fromLTRB(16, 12, 12, 8),
            child: Row(children: [
              Expanded(
                child: Text('${compactCount(_count)} comments',
                    style: const TextStyle(fontSize: 16, fontWeight: FontWeight.bold)),
              ),
              SegmentedButton<String>(
                segments: const [
                  ButtonSegment(value: 'top', label: Text('Top')),
                  ButtonSegment(value: 'newest', label: Text('Newest')),
                ],
                selected: {_sort},
                showSelectedIcon: false,
                style: const ButtonStyle(visualDensity: VisualDensity.compact),
                onSelectionChanged: (s) {
                  setState(() => _sort = s.first);
                  _refresh();
                },
              ),
            ]),
          ),
          const Divider(height: 1),
          Expanded(child: ListenableBuilder(listenable: _paged, builder: (context, _) => _list())),
          const Divider(height: 1),
          if (_suggestions.isNotEmpty)
            SizedBox(
              height: 48,
              child: ListView(
                scrollDirection: Axis.horizontal,
                padding: const EdgeInsets.fromLTRB(12, 6, 12, 0),
                children: [
                  for (final u in _suggestions)
                    Padding(
                      padding: const EdgeInsets.only(right: 6),
                      child: ActionChip(
                        avatar: Avatar(url: u.avatarUrl, name: u.displayName, size: 24),
                        label: Text('@${u.username}'),
                        onPressed: () => _pick(u),
                      ),
                    ),
                ],
              ),
            ),
          if (_replyTo != null && canComment)
            Padding(
              padding: const EdgeInsets.only(left: 16),
              child: Row(children: [
                Expanded(
                  child: Text('Replying to @${_replyTo!.author.username}', style: TextStyle(color: _muted, fontSize: 13)),
                ),
                IconButton(icon: const Icon(Icons.close, size: 18), onPressed: () => setState(() => _replyTo = null)),
              ]),
            ),
          SafeArea(
            top: false,
            child: canComment
                ? Padding(
                    padding: const EdgeInsets.fromLTRB(16, 6, 4, 6),
                    child: Row(children: [
                      Expanded(
                        child: TextField(
                          controller: _input,
                          focusNode: _focus,
                          readOnly: !signedIn,
                          onTap: signedIn ? null : () => requireLogin(context, ref),
                          onChanged: _onChanged,
                          minLines: 1,
                          maxLines: 4,
                          maxLength: 500,
                          decoration: const InputDecoration(hintText: 'Write a comment…', counterText: '', isDense: true),
                        ),
                      ),
                      if (_sending)
                        const Padding(
                          padding: EdgeInsets.all(14),
                          child: SizedBox.square(dimension: 20, child: CircularProgressIndicator(strokeWidth: 2)),
                        )
                      else
                        IconButton(icon: const Icon(Icons.send_rounded, color: brandColor), onPressed: _send),
                    ]),
                  )
                : Padding(
                    padding: const EdgeInsets.all(16),
                    child: Text('The creator turned off comments.', style: TextStyle(color: _muted)),
                  ),
          ),
        ]),
      ),
    );
  }

  Widget _list() {
    final items = _paged.items;
    return NotificationListener<ScrollNotification>(
      onNotification: (n) {
        if (n.metrics.extentAfter < 400 && _paged.hasMore && !_paged.loading) _paged.loadMore();
        return false;
      },
      child: RefreshIndicator(
        onRefresh: _refresh,
        child: ListView.builder(
          physics: const AlwaysScrollableScrollPhysics(),
          itemCount: items.length + 1,
          itemBuilder: (context, i) {
            if (i < items.length) return _thread(items[i]);
            if (_paged.hasMore || !_paged.initialized) {
              return const Padding(
                padding: EdgeInsets.all(24),
                child: Center(child: CircularProgressIndicator(strokeWidth: 2)),
              );
            }
            if (items.isNotEmpty) return const SizedBox(height: 24);
            return SizedBox(
              height: 320,
              child: EmptyState(
                icon: Icons.mode_comment_outlined,
                title: _allowComments ? 'No comments yet' : 'Comments are turned off',
                message: _allowComments ? 'Start the conversation.' : null,
              ),
            );
          },
        ),
      ),
    );
  }

  Widget _thread(Comment c) {
    final more = c.repliesCount - c.replies.length;
    final pending = !_replyCursors.containsKey(c.id) || _replyCursors[c.id] != null;
    return Column(children: [
      _tile(c),
      for (final r in c.replies) _tile(r),
      if (more > 0 && pending)
        Align(
          alignment: Alignment.centerLeft,
          child: Padding(
            padding: const EdgeInsets.only(left: 50),
            child: TextButton(
              onPressed: _loadingReplies.contains(c.id) ? null : () => _loadReplies(c),
              child: Text(more == 1 ? 'View 1 reply' : 'View $more replies',
                  style: TextStyle(color: _muted, fontSize: 12, fontWeight: FontWeight.w600)),
            ),
          ),
        ),
    ]);
  }

  Widget _tile(Comment c) {
    final reply = c.parentId != null;
    final to = c.replyToUsername;
    final small = TextStyle(color: _muted, fontSize: 12);
    return InkWell(
      onLongPress: () => _menu(c),
      child: Padding(
        padding: EdgeInsets.fromLTRB(reply ? 62 : 16, 8, 4, 8),
        child: Row(crossAxisAlignment: CrossAxisAlignment.start, children: [
          GestureDetector(
            onTap: c.author.username == null ? null : () => context.push('/user/${c.author.username}'),
            child: Avatar(url: c.author.avatarUrl, name: c.author.displayName, size: reply ? 28 : 36),
          ),
          const SizedBox(width: 10),
          Expanded(
            child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [
              Row(children: [
                Flexible(
                  child: Text(c.author.displayName,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: TextStyle(color: _muted, fontSize: 13, fontWeight: FontWeight.bold)),
                ),
                if (c.author.isVerified) const Padding(padding: EdgeInsets.only(left: 3), child: VerifiedBadge(size: 13)),
                if (c.byCreator)
                  Container(
                    margin: const EdgeInsets.only(left: 6),
                    padding: const EdgeInsets.symmetric(horizontal: 5, vertical: 1),
                    decoration: BoxDecoration(color: brandColor, borderRadius: BorderRadius.circular(4)),
                    child: const Text('Creator',
                        style: TextStyle(color: Colors.white, fontSize: 10, fontWeight: FontWeight.bold)),
                  ),
                if (c.isPinned)
                  Padding(padding: const EdgeInsets.only(left: 6), child: Icon(Icons.push_pin, size: 13, color: _muted)),
              ]),
              const SizedBox(height: 2),
              LinkText(to != null && !c.body.contains('@$to') ? '@$to ${c.body}' : c.body),
              TranslateLink(type: 'comment', id: c.id),
              const SizedBox(height: 4),
              DefaultTextStyle.merge(
                style: small,
                child: Wrap(spacing: 14, crossAxisAlignment: WrapCrossAlignment.center, children: [
                  Text(timeAgo(c.createdAt)),
                  GestureDetector(
                    onTap: () => _reply(c),
                    child: const Text('Reply', style: TextStyle(fontWeight: FontWeight.w600)),
                  ),
                  if (c.creatorLiked)
                    const Row(mainAxisSize: MainAxisSize.min, children: [
                      Icon(Icons.bolt, size: 14, color: thunderColor),
                      Text('by creator'),
                    ]),
                  if (c.isHeld) const Text('Only you can see this', style: TextStyle(fontStyle: FontStyle.italic)),
                ]),
              ),
            ]),
          ),
          Column(children: [
            IconButton(
              visualDensity: VisualDensity.compact,
              icon: Icon(Icons.bolt, size: 20, color: c.thundered ? thunderColor : _muted),
              onPressed: () => _thunder(c),
            ),
            if (c.thunders > 0) Text(compactCount(c.thunders), style: small),
          ]),
        ]),
      ),
    );
  }
}
