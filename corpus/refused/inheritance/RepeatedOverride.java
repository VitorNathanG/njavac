public class RepeatedOverride {
    @Override
    @Override // error: NJS0001
    public String toString() {
        return "";
    }
}
