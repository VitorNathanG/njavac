import java.io.FileNotFoundException;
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
        created();
        createdWithArguments();
        failing();
        retrying();
    }

    /** Objects that take the type arguments of their enclosing instance. */
    static void created() {
        System.out.println(kind(Table.ofTexts().new Row().name()));
        System.out.println(kind(Table.ofTexts().new Row().cell));
        System.out.println(kind(Table.ofNumbers().new Row().name()));
        System.out.println(kind(Table.ofNumbers().new Row().cell));
        System.out.println(kind(new Table("raw", 3).new Row().name()));
        System.out.println(kind(Table.entryGroup().new Entry().key()));
        System.out.println(kind(Table.entryGroup().new Entry().label()));
        System.out.println(Table.ofTexts().new Note(Table.texts()).origin);
        System.out.println(Table.ofTexts().new Note(Table.numbers()).origin);
        System.out.println(new Table("raw", 3).new Note(Table.numbers()).origin);
        System.out.println(Table.ofTexts().new Row() == Table.ofTexts().first());
        Table.Row row = (Table.Row) (Table.Part) Table.ofTexts().new Row();
        System.out.println(kind(row.cell));
        // A value with a wildcard, a known type argument and a cast in one expression.
        System.out.println(
                kind(Table.ofNumbers().new Row().name()) + Table.ofTexts().new Row().name().length()
                        + (int) Table.ofTexts().new Row().cell);
    }

    /** Objects with type arguments of their own beside those of their enclosing instance. */
    static void createdWithArguments() {
        System.out.println(kind(Table.ofTexts().new Group<Long>(4L).new Entry().key()));
        System.out.println(kind(Table.ofTexts().new Group<Long>(4L).new Entry().value()));
        System.out.println(kind(Table.ofTexts().new Group<Long>(4L).new Entry().label()));
        System.out.println(kind(Table.ofTexts().new Group<String>("label").new Entry().label()));
        System.out.println(kind(Table.ofNumbers().new Group<Long>(4L).new Entry().key()));
        int length = Table.ofTexts().new Group<String>("label").new Entry().label().length();
        System.out.println(length + Table.ofTexts().new Group<Long>(4L).new Entry().value());
    }

    static void failing() {
        try {
            Table.missing().new Reader(false).read();
        } catch (FileNotFoundException e) {
            System.out.println("read " + e.getMessage());
        }
        try {
            Table.missing().new Reader(true);
        } catch (FileNotFoundException e) {
            System.out.println("created " + e.getMessage());
        }
    }

    /** Exceptions that the type arguments of both classes name. */
    static void retrying() {
        InterruptedException stop = new InterruptedException("stop");
        for (int i = 0; i < 2; i++) {
            try {
                Table.missing().new Retry<InterruptedException>(stop, false).run(i == 0);
            } catch (FileNotFoundException e) {
                System.out.println("outer " + e.getMessage());
            } catch (InterruptedException e) {
                System.out.println("own " + e.getMessage());
            }
        }
        try {
            Table.missing().new Retry<InterruptedException>(stop, true);
        } catch (InterruptedException e) {
            System.out.println("created " + e.getMessage());
        }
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
