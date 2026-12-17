class Comment {
  Comment.fromJson(this.j)
      : author = UserSummary.fromJson(asJson(j['author'])),
        thunders = j['thunders_count'] as int? ?? 0,
        repliesCount = j['replies_count'] as int? ?? 0,
        thundered = j['thundered'] == true,
        creatorLiked = j['creator_liked'] == true;

  final Json j;
  final UserSummary author;
  int thunders;
  int repliesCount;
  bool thundered;
  bool creatorLiked;
  final replies = <Comment>[];

  String get id => j['id'] as String;
  String? get parentId => j['parent_id'] as String?;
  String get body => j['body'] as String? ?? '';
  String? get replyToUsername => (j['reply_to'] as Map?)?['username'] as String?;
  bool get isHeld => j['status'] == 'held';
  bool get isPinned => j['is_pinned'] == true;
  bool get byCreator => j['by_creator'] == true;
  bool get canDelete => j['can_delete'] == true;
  bool get canPin => j['can_pin'] == true;
  DateTime? get createdAt => DateTime.tryParse(j['created_at'] as String? ?? '');
}
