package outside;

public class Layered<T extends Layered.Step & Layered.Leap> {
    public interface Step {
        default String step() {
            return "step";
        }
    }

    public interface Leap extends Step {
        default String leap() {
            return "leap";
        }
    }

    public T value;
    public T[] values;

    /** The value is only a `Step`. */
    @SuppressWarnings({"unchecked", "rawtypes"})
    public static Layered<?> steps() {
        Layered layered = new Layered();
        layered.values = new Step[] {new Step() {}};
        layered.value = layered.values[0];
        return layered;
    }
}
