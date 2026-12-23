public class LibraryNullReceiverAfterArguments {
    static int index() {
        System.out.println("index");
        return 1;
    }

    static StringBuilder nothing() {
        System.out.println("nothing");
        return null;
    }

    public static void main(String[] args) {
        nothing().insert(index(), Math.abs(-1));
    }
}
