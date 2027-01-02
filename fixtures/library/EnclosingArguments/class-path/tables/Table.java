package tables;

import java.io.FileNotFoundException;
import java.util.ArrayList;
import java.util.List;

/** A generic class whose inner classes use its type parameters. */
public class Table<K, V> {
    private final K key;
    private final V value;

    public Table(K key, V value) {
        this.key = key;
        this.value = value;
    }

    public static Table<String, Integer> ofTexts() {
        return new Table<>("key", 7);
    }

    public static Table<? extends Number, ?> ofNumbers() {
        return new Table<>(2.5, "any");
    }

    public static Table<String, Integer>.Group<Long>.Entry entry() {
        return new Table<>("a", 1).new Group<>(9L).new Entry();
    }

    public static Table<String, Integer>.Group<Long> entryGroup() {
        return new Table<>("b", 2).new Group<>(8L);
    }

    public Row first() {
        return new Row();
    }

    public Table<V, K>.Row swapped() {
        return new Table<>(value, key).new Row();
    }

    public List<Row> rows() {
        List<Row> rows = new ArrayList<>();
        rows.add(new Row());
        return rows;
    }

    /** What all parts of a table have. */
    public class Part {
        public K name() {
            return key;
        }

        public void accept(K other) {
            System.out.println("part " + other);
        }
    }

    public class Row extends Part {
        public V cell = value;

        public List<V> values() {
            List<V> values = new ArrayList<>();
            values.add(value);
            return values;
        }
    }

    public class Group<C> {
        private final C label;

        public Group(C label) {
            this.label = label;
        }

        public class Entry {
            public K key() {
                return key;
            }

            public V value() {
                return value;
            }

            public C label() {
                return label;
            }
        }
    }

    /** A part whose constructors tell which of them made it. */
    public class Note extends Part {
        public final String origin;

        public Note(List<K> keys) {
            origin = "keys";
        }

        public Note(Object other) {
            origin = "other";
        }
    }

    public static List<String> texts() {
        return new ArrayList<>();
    }

    public static List<Integer> numbers() {
        return new ArrayList<>();
    }

    /** Something that can fail with an exception of the type that it is given. */
    public static class Source<E extends Exception> {
        private final E failure;

        public Source(E failure) {
            this.failure = failure;
        }

        public class Reader {
            public Reader(boolean fails) throws E {
                if (fails) {
                    throw failure;
                }
            }

            public void read() throws E {
                throw failure;
            }
        }

        public class Retry<F extends Exception> {
            private final F other;

            public Retry(F other, boolean fails) throws F {
                this.other = other;
                if (fails) {
                    throw other;
                }
            }

            public void run(boolean again) throws E, F {
                if (again) {
                    throw failure;
                }
                throw other;
            }
        }
    }

    public static Source<FileNotFoundException> missing() {
        return new Source<>(new FileNotFoundException("gone"));
    }

    /** A class outside the table that gives a row its type arguments. */
    public static class TextRow extends Table<String, Integer>.Row {
        public TextRow(Table<String, Integer> table) {
            table.super();
        }

        public void run() {
            accept("through the row");
            Table<String, Integer>.Part part = this;
            part.accept("through the part");
        }
    }
}
