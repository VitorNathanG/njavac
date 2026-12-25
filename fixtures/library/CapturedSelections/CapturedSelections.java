import java.util.ArrayList;
import java.util.List;
import selection.Shelf;

public class CapturedSelections {
    static String initial = Shelf.numbers().add("field", Shelf.numbers().items());

    public static void main(String[] args) {
        List raw = new ArrayList();
        System.out.println(Shelf.any().merge(raw));
        System.out.println(Shelf.numbers().merge(raw));
        System.out.println(Shelf.integers().merge(raw));

        System.out.println(initial);
        System.out.println(Shelf.strings().add("same", Shelf.strings().items()));
        System.out.println(Shelf.any().add("any", Shelf.any().items()));
        System.out.println(Shelf.integers().add("super", Shelf.integers().items()));
        System.out.println(Shelf.numbers().add(new Object() {
            public String toString() {
                return "inner";
            }
        }, Shelf.numbers().items()));
    }
}
