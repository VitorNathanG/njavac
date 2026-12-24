// An interface can contain the entry method.
public interface InterfaceEntry {
    int START = 2;

    private static int next(int value) {
        return value + START;
    }

    static void main(String[] args) {
        InterfaceEntry entry = new EntryUser();
        System.out.println(next(args.length) + entry.name());
    }

    default String name() {
        return " entry";
    }
}

class EntryUser implements InterfaceEntry {}
