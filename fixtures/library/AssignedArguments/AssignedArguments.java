import shelves.Shelf;

public class AssignedArguments {
    public static void main(String[] args) {
        Shelf.words = Shelf.names();
        System.out.println(Shelf.words.size());
        Shelf.characters = Shelf.words;
        System.out.println(Shelf.characters.get(0).length());
        Shelf.words = Shelf.raw();
        System.out.println(Shelf.words.size());
        Shelf.groups[0] = args.length == 0 ? Shelf.names() : Shelf.raw();
        Shelf.groups[1] = null;
        System.out.println(Shelf.groups[0].get(1) + Shelf.groups[1]);
        Shelf.number = 7;
        System.out.println(Shelf.number.compareTo(6));
        Shelf.type = String.class;
        System.out.println(Shelf.type.getSimpleName());
    }
}
