import createdvariable.Shelf;

public class CreatedThroughTypeVariable {
    static String kind(Object value) {
        return "object";
    }

    static String kind(String value) {
        return "text";
    }

    public static void main(String[] args) {
        // The type of the shelf is a type variable with the bound `Shelf<String>`.
        System.out.println(kind(Shelf.ofAny().shelf().new Book().title()));
        System.out.println(kind(Shelf.ofAny().shelf().new Page<Integer>().title()));
    }
}
