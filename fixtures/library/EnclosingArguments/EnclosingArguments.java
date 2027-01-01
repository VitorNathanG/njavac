import tables.Table;

/** Members of inner classes whose types name the type parameters of the classes around them. */
public class EnclosingArguments {
    static String kind(Object value) {
        return "object " + value;
    }

    static String kind(String value) {
        return "text " + value.length();
    }

    static String kind(Integer value) {
        return "integer " + (value + 1);
    }

    static String kind(Number value) {
        return "number " + value.intValue();
    }

    static String kind(Long value) {
        return "long " + (value + 1);
    }

    public static void main(String[] args) {
        Table.Part raw = Table.ofTexts().first();
        System.out.println(kind(raw.name()));
        System.out.println(kind(Table.ofTexts().first().name()));
        System.out.println(kind(Table.ofTexts().first().cell));
        System.out.println(kind(Table.ofTexts().first().values().get(0)));
        System.out.println(kind(Table.ofTexts().swapped().name()));
        System.out.println(kind(Table.ofTexts().swapped().cell));
        System.out.println(kind(Table.ofTexts().rows().get(0).cell));
        System.out.println(kind(Table.ofNumbers().first().name()));
        System.out.println(kind(Table.ofNumbers().first().cell));
        System.out.println(kind(Table.entry().key()));
        System.out.println(kind(Table.entry().value()));
        System.out.println(kind(Table.entry().label()));
        int sum = Table.ofTexts().first().cell + Table.ofTexts().first().values().get(0);
        System.out.println(sum);
        System.out.println(Table.ofTexts().first().name() == "key");
        new Shouting().run();
    }

    /** Overrides a method whose parameter has the type argument of the table. */
    static class Shouting extends Table.TextRow {
        Shouting() {
            super(Table.ofTexts());
        }

        public void accept(String other) {
            System.out.println("shouting " + other.length());
        }
    }
}
