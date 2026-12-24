public class GenericSupertype implements Comparable<String> { // error: NJP1001
    public int compareTo(String other) {
        return 0;
    }
}
