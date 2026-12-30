#include <iostream>
#include "SQLiteCpp/SQLiteCpp.h"

int main() {
    try {
        // A name such as "library.db" keeps the database as a file.
        SQLite::Database database(":memory:", SQLite::OPEN_READWRITE | SQLite::OPEN_CREATE);
        database.exec("CREATE TABLE book(title TEXT, author TEXT, year INTEGER)");

        // Either all of it happens or nothing.
        SQLite::Transaction transaction(database);
        SQLite::Statement insert(database, "INSERT INTO book VALUES (?, ?, ?)");
        struct { const char *title, *author; int year; } books[] = {
            {"Dune", "Herbert", 1965}, {"Emma", "Austen", 1815}, {"Persuasion", "Austen", 1817}};
        for (const auto &book : books) {
            insert.bind(1, book.title);
            insert.bind(2, book.author);
            insert.bind(3, book.year);
            insert.exec();
            insert.reset();
        }
        transaction.commit();

        SQLite::Statement question(database, "SELECT title, year FROM book WHERE author = ? ORDER BY year");
        question.bind(1, "Austen");
        while (question.executeStep())
            std::cout << question.getColumn(0).getString() << " (" << question.getColumn(1).getInt() << ")\n";
    } catch (const SQLite::Exception &problem) {
        std::cerr << problem.what() << "\n";
        return 1;
    }
}
