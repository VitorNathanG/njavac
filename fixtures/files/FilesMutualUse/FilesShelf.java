class FilesShelf {
    static final int SIZE = FilesBook.PAGES / 5;
    static int count = FilesMutualUse.log("shelf");

    final String name;
    final FilesBook[] books = new FilesBook[SIZE];
    private int used;

    FilesShelf(String name) {
        this.name = name;
    }

    FilesShelf add(FilesBook book) {
        books[used++] = book;
        book.shelf = this;
        return this;
    }

    int pages() {
        int sum = 0;
        for (int i = 0; i < used; i++) {
            sum += books[i].pages;
        }
        return sum;
    }

    public String toString() {
        String text = name + ":";
        for (int i = 0; i < used; i++) {
            text += books[i];
        }
        return text;
    }
}
