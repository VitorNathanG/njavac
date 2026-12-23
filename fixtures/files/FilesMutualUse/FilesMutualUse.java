public class FilesMutualUse {
    static final int LIMIT = FilesShelf.SIZE + 1;
    static int step;

    static int log(String name) {
        step++;
        System.out.println(step + " " + name);
        return step;
    }

    public static void main(String[] args) {
        System.out.println(LIMIT + " " + FilesBook.TITLE);
        FilesShelf shelf = new FilesShelf("top");
        shelf.add(new FilesBook("one", 3)).add(new FilesBook("two", 4));
        System.out.println(shelf + " " + shelf.pages());
        System.out.println(shelf.books[1].shelf == shelf);
        // The better match for an `int` is private in its class.
        System.out.println(FilesBook.kind(1) + " " + FilesBook.ownKind());
        FilesShelf.count *= 10;
        shelf.books[0].pages += LIMIT;
        System.out.println(FilesShelf.count + " " + shelf.pages());
    }
}
