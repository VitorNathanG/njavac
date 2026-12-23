class FilesBook {
    static final int PAGES = 10;
    static final String TITLE = "book" + PAGES + FilesMutualUse.LIMIT;
    static int first = FilesMutualUse.log("book after " + FilesShelf.count);

    FilesShelf shelf;
    int pages;
    private final String title;

    FilesBook(String title, int pages) {
        this.title = title;
        this.pages = pages;
    }

    private static String kind(int value) {
        return "int";
    }

    static String kind(long value) {
        return "long";
    }

    static String ownKind() {
        return kind(1);
    }

    public String toString() {
        return "[" + title + " on " + shelf.name + "]";
    }
}
