package uses;

/** Has none of the interfaces of `Integer` and `String`. */
public class Mark {
    private final String name;

    public Mark(String name) {
        this.name = name;
    }

    @Override
    public String toString() {
        return name;
    }
}
