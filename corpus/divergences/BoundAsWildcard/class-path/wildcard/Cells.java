package wildcard;

import java.util.List;

public class Cells {
    public static class Cell<T extends Number> { }
    public static List<Cell<?>> any() { return null; }
    public static String over(Object o) { return "Object"; }
    public static String over(List<Cell<? extends Number>> l) { return "List<Cell<? extends Number>>"; }
}
