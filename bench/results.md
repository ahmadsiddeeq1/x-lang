# Phase 0 token counts

Tokens counted with tiktoken (`o200k_base`, `cl100k_base`). Ratio = original tokens / X tokens.
"Raw" is each file as an AI reads it. "Stripped" drops full-line comments and blank lines on both sides.

| Slice | Original lines | X lines | Original tokens | X tokens | Ratio | Ratio (cl100k) | Ratio, stripped |
|---|---:|---:|---:|---:|---:|---:|---:|
| S1 Accounts, sign-in, profile and daily AI limits (AI quiz) | 1,226 | 145 | 9,216 | 1,249 | 7.38× | 6.88× | 6.61× |
| S2 Catalog, questions, bookmarks and AI explanations (AI quiz) | 1,273 | 250 | 10,078 | 2,500 | 4.03× | 3.87× | 3.78× |
| S3 Practice sessions, question picking and AI grading (AI quiz) | 1,549 | 330 | 13,038 | 3,710 | 3.51× | 3.09× | 3.17× |
| S4 Admin panel: subjects with chapters, users (AI quiz, Filament) | 807 | 82 | 5,893 | 929 | 6.34× | 4.9× | 6.25× |
| S5 Comments: API and the app's comment sheet (Trendify, Laravel + Flutter) | 864 | 293 | 8,642 | 3,009 | 2.87× | 2.81× | 2.82× |
| **Total** | **5,719** | **1,100** | **46,867** | **11,397** | **4.11×** | **3.77×** | **3.84×** |

With the X support files counted too (config and extern declarations, 643 tokens): **3.89×** (o200k), 3.58× (cl100k).

S5 by part (o200k raw): app 4,246 → 1,620 (2.62×); backend 4,396 → 1,389 (3.16×).

The spec (`docs/SPEC.md`, 359 lines): **6,764** tokens (o200k), 6,819 (cl100k).

## Files

| Slice | File | Lines | Tokens (o200k) | Stripped |
|---|---|---:|---:|---:|
| S1 | Q/app/Http/Controllers/Api/V1/AuthController.php | 78 | 647 | 647 |
| S1 | Q/app/Http/Controllers/Api/V1/ProfileController.php | 87 | 688 | 623 |
| S1 | Q/app/Http/Controllers/Api/V1/ApiController.php | 38 | 274 | 219 |
| S1 | Q/app/Http/Requests/Api/RegisterRequest.php | 30 | 237 | 237 |
| S1 | Q/app/Http/Requests/Api/LoginRequest.php | 18 | 90 | 90 |
| S1 | Q/app/Http/Requests/Api/UpdateProfileRequest.php | 36 | 286 | 271 |
| S1 | Q/app/Http/Requests/Api/ChangePasswordRequest.php | 18 | 94 | 94 |
| S1 | Q/app/Http/Requests/Api/DeleteAccountRequest.php | 16 | 61 | 61 |
| S1 | Q/app/Http/Requests/Api/StageBranch.php | 41 | 250 | 231 |
| S1 | Q/app/Http/Resources/UserResource.php | 28 | 231 | 225 |
| S1 | Q/app/Http/Middleware/EnsureUserIsActive.php | 24 | 119 | 100 |
| S1 | Q/app/Models/User.php | 93 | 523 | 497 |
| S1 | Q/app/Models/UserDailyUsage.php | 27 | 160 | 121 |
| S1 | Q/app/Rules/IraqiPhoneRule.php | 30 | 198 | 178 |
| S1 | Q/app/Support/IraqiPhone.php | 40 | 328 | 236 |
| S1 | Q/app/Enums/UserRole.php | 23 | 95 | 95 |
| S1 | Q/app/Enums/Concerns/EnumHelpers.php | 30 | 134 | 113 |
| S1 | Q/app/Http/Responses/ApiResponse.php | 61 | 495 | 410 |
| S1 | Q/app/Exceptions/ApiException.php | 28 | 175 | 125 |
| S1 | Q/app/Exceptions/ApiExceptionRenderer.php | 89 | 759 | 734 |
| S1 | Q/app/Services/Usage/UsageLimiter.php | 143 | 1,123 | 927 |
| S1 | Q/app/Enums/AiFeature.php | 42 | 279 | 250 |
| S1 | Q/app/Providers/AppServiceProvider.php | 47 | 393 | 329 |
| S1 | Q/bootstrap/app.php | 29 | 256 | 236 |
| S1 | Q/database/migrations/2026_11_28_110003_create_ai_usage_tables.php | 49 | 409 | 372 |
| S1 | Q/database/migrations/0001_01_01_000000_create_users_table.php (lines 15-32) | 18 | 197 | 178 |
| S1 | Q/routes/api.php (lines 1-7,9-10,12-47,49-62,64-67) | 63 | 715 | 647 |
| S1 | X/quiz/src/app.x | 17 | 86 | 85 |
| S1 | X/quiz/src/accounts.x | 128 | 1,163 | 1,163 |
| S2 | Q/app/Http/Controllers/Api/V1/CatalogController.php | 106 | 955 | 884 |
| S2 | Q/app/Http/Controllers/Api/V1/QuestionController.php | 75 | 769 | 728 |
| S2 | Q/app/Http/Controllers/Api/V1/BookmarkController.php | 49 | 401 | 400 |
| S2 | Q/app/Http/Requests/Api/QuestionIndexRequest.php | 28 | 230 | 230 |
| S2 | Q/app/Http/Resources/QuestionResource.php | 80 | 716 | 635 |
| S2 | Q/app/Http/Resources/SubjectResource.php | 36 | 319 | 313 |
| S2 | Q/app/Http/Resources/StageResource.php | 27 | 166 | 160 |
| S2 | Q/app/Http/Resources/ChapterResource.php | 23 | 122 | 116 |
| S2 | Q/app/Models/Subject.php | 106 | 693 | 659 |
| S2 | Q/app/Models/Question.php | 152 | 1,122 | 1,040 |
| S2 | Q/app/Models/Chapter.php | 71 | 467 | 434 |
| S2 | Q/app/Models/Stage.php | 39 | 195 | 195 |
| S2 | Q/app/Models/Branch.php | 28 | 135 | 135 |
| S2 | Q/app/Enums/ExamRound.php | 79 | 660 | 573 |
| S2 | Q/app/Enums/QuestionType.php | 31 | 162 | 144 |
| S2 | Q/app/Enums/QuestionOrigin.php | 35 | 180 | 180 |
| S2 | Q/app/Enums/QuestionStatus.php | 35 | 172 | 172 |
| S2 | Q/app/Enums/Difficulty.php | 25 | 111 | 111 |
| S2 | Q/app/Services/Practice/QuestionExplainer.php | 123 | 1,136 | 1,084 |
| S2 | Q/database/migrations/0001_01_01_000000_create_catalog_tables.php | 66 | 543 | 472 |
| S2 | Q/database/migrations/2026_11_28_110000_create_content_tables.php (lines 53-69,129-162) | 51 | 748 | 710 |
| S2 | Q/database/migrations/2026_11_28_110001_create_practice_tables.php (lines 67-74) | 8 | 76 | 76 |
| S2 | X/quiz/src/catalog.x | 250 | 2,500 | 2,499 |
| S3 | Q/app/Http/Controllers/Api/V1/PracticeController.php | 136 | 1,257 | 1,144 |
| S3 | Q/app/Http/Controllers/Api/V1/FileController.php | 31 | 201 | 155 |
| S3 | Q/app/Http/Requests/Api/StartPracticeRequest.php | 48 | 380 | 379 |
| S3 | Q/app/Http/Requests/Api/SubmitPracticeRequest.php | 36 | 339 | 288 |
| S3 | Q/app/Http/Resources/PracticeSessionResource.php | 60 | 720 | 704 |
| S3 | Q/app/Http/Resources/PracticeItemResource.php | 45 | 326 | 283 |
| S3 | Q/app/Services/Practice/PracticeService.php | 311 | 2,849 | 2,412 |
| S3 | Q/app/Services/Practice/QuestionPicker.php | 140 | 1,088 | 898 |
| S3 | Q/app/Services/Practice/SessionScorer.php | 67 | 533 | 473 |
| S3 | Q/app/Services/Practice/AnswerGrader.php | 213 | 2,195 | 2,035 |
| S3 | Q/app/Jobs/GradePracticeSessionJob.php | 90 | 565 | 513 |
| S3 | Q/app/Models/PracticeSession.php | 64 | 422 | 422 |
| S3 | Q/app/Models/PracticeAnswer.php | 36 | 196 | 196 |
| S3 | Q/app/Models/PracticeSessionFile.php | 29 | 168 | 153 |
| S3 | Q/app/Enums/PracticeMode.php | 23 | 102 | 102 |
| S3 | Q/app/Enums/PracticeStatus.php | 38 | 215 | 215 |
| S3 | Q/app/Enums/PracticeSource.php | 34 | 203 | 175 |
| S3 | Q/app/Enums/PracticeQuestionType.php | 27 | 154 | 125 |
| S3 | Q/app/Enums/Verdict.php | 48 | 281 | 258 |
| S3 | Q/database/migrations/2026_11_28_110001_create_practice_tables.php (lines 11-65) | 55 | 662 | 648 |
| S3 | Q/app/Services/Bank/QuestionNormalizer.php (lines 140-157) | 18 | 182 | 182 |
| S3 | X/quiz/src/practice.x | 330 | 3,710 | 3,710 |
| S4 | Q/app/Providers/Filament/AdminPanelProvider.php | 72 | 519 | 461 |
| S4 | Q/app/Filament/Resources/Subjects/SubjectResource.php | 61 | 393 | 393 |
| S4 | Q/app/Filament/Resources/Subjects/Schemas/SubjectForm.php | 74 | 529 | 529 |
| S4 | Q/app/Filament/Resources/Subjects/Tables/SubjectsTable.php | 72 | 524 | 524 |
| S4 | Q/app/Filament/Resources/Subjects/RelationManagers/ChaptersRelationManager.php | 111 | 837 | 837 |
| S4 | Q/app/Filament/Resources/Subjects/Pages/CreateSubject.php | 12 | 60 | 60 |
| S4 | Q/app/Filament/Resources/Subjects/Pages/EditSubject.php | 22 | 119 | 119 |
| S4 | Q/app/Filament/Resources/Subjects/Pages/ListSubjects.php | 20 | 93 | 93 |
| S4 | Q/app/Filament/Resources/Users/UserResource.php | 59 | 382 | 382 |
| S4 | Q/app/Filament/Resources/Users/Schemas/UserForm.php | 101 | 894 | 881 |
| S4 | Q/app/Filament/Resources/Users/Tables/UsersTable.php | 137 | 1,165 | 1,165 |
| S4 | Q/app/Filament/Resources/Users/Pages/CreateUser.php | 12 | 59 | 59 |
| S4 | Q/app/Filament/Resources/Users/Pages/EditUser.php | 34 | 227 | 208 |
| S4 | Q/app/Filament/Resources/Users/Pages/ListUsers.php | 20 | 92 | 92 |
| S4 | X/quiz/src/admin.x | 82 | 929 | 929 |
| S5 | T/backend/app/Http/Controllers/Api/V1/CommentController.php | 284 | 3,288 | 3,130 |
| S5 | T/backend/app/Http/Resources/CommentResource.php | 41 | 421 | 421 |
| S5 | T/backend/app/Models/Comment.php | 41 | 219 | 219 |
| S5 | T/backend/database/migrations/2026_10_15_200003_create_engagement_and_trending_tables.php (lines 20-45) | 26 | 287 | 287 |
| S5 | T/backend/routes/api.php (lines 64-65,164-168,222) | 8 | 181 | 181 |
| S5 | T/mobile/lib/features/feed/comments_sheet.dart | 433 | 3,978 | 3,966 |
| S5 | T/mobile/lib/core/models.dart (lines 341-371) | 31 | 268 | 268 |
| S5 | X/trendify/src/comments.x (lines 1-133) | 133 | 1,389 | 1,389 |
| S5 | X/trendify/src/comments.x (lines 134-293) | 160 | 1,620 | 1,620 |
| support | X/quiz/src/config.x | 12 | 116 | 92 |
| support | X/quiz/src/externs.x | 15 | 146 | 114 |
| support | X/trendify/src/app.x | 12 | 95 | 60 |
| support | X/trendify/src/externs.x | 26 | 286 | 222 |
