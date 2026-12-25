public class NarrowedElement {
    public static void main(String[] args) {
        for (byte value
                :
                new int[] {1}) { // error: NJS0001
        }
    }
}
