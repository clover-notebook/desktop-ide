#include <stdio.h>
#include "sqlite3.h"

int main(void) {
    sqlite3 *db;
    char *error = NULL;
    // A name such as "library.db" keeps the database as a file.
    if (sqlite3_open(":memory:", &db) != SQLITE_OK) return 1;
    sqlite3_exec(db,
                 "CREATE TABLE book(title TEXT, author TEXT, year INTEGER);"
                 "INSERT INTO book VALUES"
                 " ('Dune', 'Herbert', 1965),"
                 " ('Emma', 'Austen', 1815),"
                 " ('Persuasion', 'Austen', 1817);",
                 NULL, NULL, &error);
    if (error) {
        printf("SQL error: %s\n", error);
        return 1;
    }

    // A ? keeps values apart from the SQL text.
    sqlite3_stmt *books;
    sqlite3_prepare_v2(db, "SELECT title, year FROM book WHERE author = ? ORDER BY year", -1, &books, NULL);
    sqlite3_bind_text(books, 1, "Austen", -1, SQLITE_STATIC);
    while (sqlite3_step(books) == SQLITE_ROW)
        printf("%s (%d)\n", (const char *)sqlite3_column_text(books, 0), sqlite3_column_int(books, 1));
    sqlite3_finalize(books);
    sqlite3_close(db);
    return 0;
}
