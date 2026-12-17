use Illuminate\Database\Eloquent\Relations\HasMany;

    public function comments(): HasMany
    {
        return $this->hasMany(Comment::class);
    }
