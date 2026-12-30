#include <lmdb.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

/* Ends the program when something went wrong, and says what. */
static void check(int result) {
    if (result == 0) return;
    fprintf(stderr, "LMDB: %s\n", mdb_strerror(result));
    exit(1);
}

static MDB_val as_value(const char *text) {
    return (MDB_val){strlen(text) + 1, (void *)text};
}

int main(void) {
    MDB_env *store;
    MDB_txn *change;
    MDB_dbi birds;
    check(mdb_env_create(&store));
    /* One file instead of a folder. */
    check(mdb_env_open(store, "birds.db", MDB_NOSUBDIR, 0664));

    /* Everything between begin and commit is saved together, or not at all. */
    const char *names[][2] = {{"robin", "18 g"}, {"swan", "11 kg"}, {"crow", "500 g"}};
    check(mdb_txn_begin(store, NULL, 0, &change));
    check(mdb_dbi_open(change, NULL, 0, &birds));
    for (int i = 0; i < 3; i++) {
        MDB_val key = as_value(names[i][0]), value = as_value(names[i][1]);
        check(mdb_put(change, birds, &key, &value, 0));
    }
    check(mdb_txn_commit(change));

    MDB_txn *look;
    MDB_cursor *cursor;
    MDB_val key, value;
    check(mdb_txn_begin(store, NULL, MDB_RDONLY, &look));
    check(mdb_cursor_open(look, birds, &cursor));
    while (mdb_cursor_get(cursor, &key, &value, MDB_NEXT) == 0)
        printf("%-6s %s\n", (const char *)key.mv_data, (const char *)value.mv_data);
    mdb_cursor_close(cursor);
    mdb_txn_abort(look);
    mdb_env_close(store);

    remove("birds.db");
    remove("birds.db-lock");
    return 0;
}
