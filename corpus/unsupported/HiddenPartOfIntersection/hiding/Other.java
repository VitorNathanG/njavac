package hiding;

public interface Other {
    default String over(Object value) {
        return "Other";
    }
}
