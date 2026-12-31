package stored;

public class Mixed<T extends Red & Blue> extends Pear {
    static <T extends Red & Blue> Mixed<T> like(Mixed<T> other) {
        return new Mixed<>();
    }

    Mixed<T> itself() {
        return this;
    }

    @Override
    public String toString() {
        return "mixed";
    }
}
