import store.Shelf;

public class OwnLibrary {
    public static void main(String[] args) {
        Shelf shelf = Shelf.labeled("books");
        System.out.println(Shelf.labeled("books").item().length());
        shelf.require("books");
        shelf.require("tools");
    }
}
