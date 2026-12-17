# Not counted: mirrors config/ai.php and config/auth.php, which are left out of the Laravel count too.
config
  token_days = 365d
  limits = {generate: 10, grade: 10, explain: 20}
  max_questions = 20
  max_files = 6
  max_file_size = 10MB
  exam_minutes_written = 6
  exam_minutes_objective = 2
  text_model = "gpt-4o-mini"
  grading_model = "gpt-4o"
