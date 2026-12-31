package throughbound;

public class Hold<X> {
    public interface Extra { }

    public interface Own extends Extra { }

    public static class Base {
        public boolean equals(String text) {
            return true;
        }
    }

    public static class Both extends Base implements Own { }

    public static class Duo<T extends Extra, U extends Base> {
        public T value;
    }

    public Duo<? extends Own, ? super X> duo;

    public static Hold<Own> own() {
        Duo<Own, Base> duo = new Duo<>();
        duo.value = new Both();
        Hold<Own> hold = new Hold<>();
        hold.set(duo);
        return hold;
    }

    @SuppressWarnings("unchecked")
    private void set(Duo<?, ?> value) {
        duo = (Duo<? extends Own, ? super X>) value;
    }
}
