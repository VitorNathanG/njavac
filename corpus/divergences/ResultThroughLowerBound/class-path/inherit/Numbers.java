package inherit;

public class Numbers {
    public interface Any {
        Number number();
    }

    public interface Whole {
        Integer number();
    }

    public interface Both<T extends Integer> extends Any, Whole {
    }

    static class One<T extends Integer> implements Both<T> {
        public Integer number() {
            return 1;
        }
    }
}
