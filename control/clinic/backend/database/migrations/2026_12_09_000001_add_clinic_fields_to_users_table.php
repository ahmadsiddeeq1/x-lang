<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\Schema;

return new class extends Migration
{
    public function up(): void
    {
        Schema::table('users', function (Blueprint $table) {
            $table->string('name', 80)->change();
            $table->string('email')->nullable()->change();
            $table->string('phone', 20)->nullable()->unique()->after('name');
            $table->string('role', 20)->default('patient')->index()->after('password');
            $table->boolean('is_active')->default(true)->after('role');
            $table->timestamp('last_login_at')->nullable()->after('is_active');
        });
    }

    public function down(): void
    {
        Schema::table('users', function (Blueprint $table) {
            $table->dropColumn(['phone', 'role', 'is_active', 'last_login_at']);
            $table->string('email')->nullable(false)->change();
            $table->string('name')->change();
        });
    }
};
