import java.util.List;
import literals.Kinds;

public class TypedClassLiterals {
    String name() {
        return "own";
    }

    public static void main(String[] args) throws Exception {
        Kinds.text = String.class;
        Kinds.integer = int.class;
        System.out.println(Kinds.integer + " " + (Kinds.integer == Integer.class));
        Kinds.integer = Integer.class;
        Kinds.nothing = void.class;
        Kinds.list = List.class;
        Kinds.array = int[].class;
        Kinds.number = long.class;
        Kinds.above = Number.class;
        System.out.println(Kinds.nothing + " " + Kinds.list + " " + Kinds.array.getName());
        System.out.println(Kinds.number + " " + Kinds.above);

        System.out.println(Kinds.text(String.class));
        System.out.println(Kinds.text(Integer.class));
        System.out.println(Kinds.text(args.length == 0 ? String.class : Integer.class));
        System.out.println(Kinds.number(double.class));
        System.out.println(Kinds.number(String.class));
        System.out.println(Kinds.number(void.class));

        Object value = "a";
        System.out.println(Kinds.show(String.class.cast(value)));
        System.out.println(Kinds.show(int.class.cast(null)));
        System.out.println(Kinds.show(Integer.class.cast(7)));
        TypedClassLiterals own = TypedClassLiterals.class.cast(new TypedClassLiterals());
        System.out.println(own.name());
        System.out.println(Kinds.show(String.class.newInstance()));

        System.out.println(String.class == Kinds.text);
        System.out.println(Integer.class == int.class);
        System.out.println(void.class != Void.class);
        System.out.println(Number.class == Kinds.above);
        System.out.println(List.class == Kinds.list);
    }
}
