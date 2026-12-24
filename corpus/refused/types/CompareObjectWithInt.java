public class CompareObjectWithInt {
    static boolean m(Object o) {
        return o == 1; // error: NJS0001
    }
}
