# Not counted: code outside the five slices (books, question banks, predictions, AI and PDF helpers).
# The Laravel side leaves the same code out.
extern model Book
extern model BookChunk
extern model QuestionSource
extern model QuestionFamily
extern model PredictionSet
extern fn arabic_normalize(t text) text
extern fn clean_text(t text?) text?
extern fn decode_vector(v json?) [num]?
extern fn book_has_content(s Subject) bool
extern fn generate_questions(s Subject, chapters [int], type PracticeQuestionType, count int, user User) [Question]
extern fn write_explanation(q Question) text
extern fn grade_written(s PracticeSession, answers [PracticeAnswer]) Grading
